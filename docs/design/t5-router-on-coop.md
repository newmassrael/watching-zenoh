# T5, the router on the cooperative engine: the boundary, the seams and the first steps

Status: design note for step T5 of `docs/design/tokio-engine-exit.md` (section 3, row T5; section 2.4).
Read at `origin/main` `d0a6cb9d9a`. Nothing was built or run for it; every line number below was
read off that tree.

T5 puts the router role on the cooperative engine as the intermediate of section 2.4: one cooperative
engine holds the router role over every face, over the router tables T1 lifts, with no second router.
This note fixes where the line between the router core and the tokio engine runs today, the seams the
cooperative engine needs to drive a router face, and the order of small landings that gets there.

## 1. The boundary today

### 1.1 Already in `wz-router-core` (no engine named, `no_std` with `alloc`)

| Module | What it holds |
|---|---|
| `face` | the face id and the reserved ids |
| `face_io` | `FaceIo` (`face_io.rs:35`): the face as the router reads and sends through it, 30 methods, the OUTBOUND seam. `FaceRouter` is generic over it since `41e174cb8c` |
| `client_store`, `keyexpr_index`, `persistent_map`, `hash` | the stores of the tables and what they are built on |
| `linkstate_interest`, `linkstate_pending`, `future_interest`, `interest_broker` | the interest tables, the pending-query return table, the broker's pending interests |
| `tick`, `counter` | the time the tables are told by their caller; the witnesses |
| `gossip` | `GossipCore`, the sans-I/O gossip of a peer (T2b), which the cooperative engine already runs (`wz-capi-coop/src/engine/gossip.rs`) |
| `interceptor`, `interceptor_rules` | the interceptor chain, its contexts, its enforcers and their rules (T1 (c)); the time is the context's (`InterceptorContext::now`) |
| `routing_region` | the regions a node serves, the hat kind of each and the inter-region filter (R1, under `routing-regions`) |

About 8,400 lines. Every module here is called code: it takes the time, the face and the message from
its caller and does no I/O.

### 1.2 Still in `wz-runtime-tokio`

The forwarder itself, `FaceRouter<F: FaceIo>` (`router_forward.rs:3133`; `RouterForwarder` is
`FaceRouter<TokioFace>`, `:479`): `router_forward.rs` holds 16,407 production lines before its test
module and 23 submodules (13,316 lines, about half of them tests). It is generic over the face it sends
to, and it is still tied to the tokio engine in these places, each read from the tree:

1. **The inbound seam is the tokio engine's.** The accept loop hands a face's records to the router
   through `FaceForwarder` (`accept_loop.rs:753`, implemented at `router_forward.rs:16133`). It
   names the tokio session type (`register`, `admit` and `refuses_face` take
   `&Arc<SessionLinkActions>`) and the tokio wake type (`read_gate`, `wake_signal` and
   `deadline_revised` answer `Arc<tokio::sync::Notify>`, `router_forward.rs:16192`, `:16199`). What
   it carries is otherwise neutral: the records come as the session core's `IterationEvent`
   (`wz-session-core/src/driver_loop.rs:386`).
2. **The wakers are `tokio::sync::Notify`.** A face's gate (`FaceRuntime::gate_wake`,
   `router_forward/face_runtime.rs`) and the egress loop's wake (`router_forward/egress.rs:460`, `:481`,
   `:1253`, `:1285`).
3. **The egress offload is a tokio task or a thread.** A chain of fragments to a slow face is sent off
   the routing thread by `spawn_blocking` on the current runtime or a `std::thread`
   (`egress.rs:896-903`).
4. **The autoconnect intents leave by a tokio channel** (`enable_autoconnect`,
   `router_forward.rs:5698`), which the accept loop drains.
5. **The locks are the runtime's aliases of the std locks** (`PlainMutex`, `PlainRwLock`: 43 sites in
   `router_forward.rs` alone; `sync.rs:49`, `:440`). The session core already has the seam for this,
   `LockFamily` (`wz-session-core/src/plane_lock.rs:19`), with a std family and the cooperative
   engine's.
6. **Crate modules it names that are not the tables.** Without tokio in them: `routing_region` (381
   production lines), `route_cache` (777), `linkstate_routes` (1,148), `shm_relay` (859, a POSIX
   shared-memory relay). Of these, `route_cache` keeps its routes under the locks of item 5 (`kept`, a
   `PlainRwLock` read by every forwarding thread at once, `route_cache.rs:177`; `at`, a `PlainMutex`,
   `:437`), and `linkstate_routes` computes through it, so neither is free of the engine's locks. Of the engine: `accept_loop` (`FaceId`, `SessionAuth`,
   `DialIntentReceiver`), `multicast_pipeline` (the group's transmit producer, `:2061`, `:4815`),
   `link_registry`, `session_lifecycle_open::NodeLocators`, `reassembly::REASSEMBLY_CHAIN_CAP`.
7. **The admin rows** are the forwarder's: `admin_sessions` (`:2289`, `:5916`), `admin_subscribers`
   (`:12916`), `admin_queryables` (`:12923`) and the views beside them (`RouterSessionsView`,
   `RouterDeclarationsView`, `RouterSessionDirectory`). They read the tables and name no engine, but
   they are methods of the forwarder and move with it (T1 (d) as settled). The face's own row is already
   the router core's (`FaceIo::admin_session`).
8. **The face drive.** What calls the forwarder is the tokio accept loop's per-face drive
   (`peer_loop_shared`, `accept_loop.rs:5514`), composed into a node by the tokio router node of the
   C ABI (`wz-capi-core/src/drive/router_node.rs`, 1,145 lines, with `router_node/engine.rs`, 1,563, and
   `router_node/local_face.rs`, 1,358).

### 1.3 The cooperative engine today

It runs gossip from the router core and drives its own faces (`DirectFace`,
`wz-capi-coop/src/engine/direct.rs`; the faces a listen adds, `engine/faces_added.rs`). It forwards
nothing between faces: each record is dispatched under the session's lock and handed to the
program's callback. Its lock order is the one section 2.4 states: a face's read lock, then the
session's lock; a face's send lock taken with neither held, from a plan made under the session's lock
(`docs/design/u1-one-session-core.md`, section 3.3, and 3.8).

## 2. The seams the cooperative engine needs

Each seam below has its first use in the tokio engine and its second, real one in the cooperative
engine's router; none is added for one implementation.

| Seam | Today | What it becomes | First use | Second use |
|---|---|---|---|---|
| **Out: the face a router sends through** | `FaceIo`, in the router core | unchanged; a second implementation | `TokioFace` (`router_forward/engine_face.rs`) | the cooperative `DirectFace`: a leg written under the face's own send lock from the router's plan |
| **In: the records a face hands the router** | `FaceForwarder`, in the tokio engine, over `Arc<SessionLinkActions>` and `Notify` | a router-core trait over the engine's face `F: FaceIo` and the engine's wake (below): `register`, `admit`, `deregister`, `forward`, `tick`, the gate, `held_face`, `refuses_face` and the multicast-ingress arms | the tokio accept loop, through an adapter that builds `TokioFace` from the session it holds | the cooperative read: each record it steps on a router face is handed to `forward` under the session's lock |
| **Wake** | `Arc<tokio::sync::Notify>` | an engine-supplied wake handle, named by the router core as a trait | `Notify` | the cooperative engine's wakers (L3's) |
| **Locks** | `PlainMutex` / `PlainRwLock`, std | the session core's `LockFamily`, widened to a mutex and a read-write lock (`type Mutex<T>`, `type RwLock<T>`; `with`, `read`, `write`), so a lock the forwarding threads read at once stays shared | the std family | the cooperative engine's family (an OS mutex on a host, a critical section on a target) |
| **Egress offload** | `spawn_blocking` or a thread | an engine hook that runs a long send off the routing thread, or inline | a tokio task | inline, from the plan, which is section 2.4's intermediate; T8's per-core engines replace it |
| **Dial intents** | a tokio unbounded channel | a queue in the router core the engine drains at its step (`plane_lock::Queued`) | the accept loop's drain | the cooperative engine's dial |

What stays out of T5's first cut, and why:

- **Multicast group faces** (`router-multicast-faces`): carried since by G1 (the row after R8g): a
  node's router holds the one group its session joins as a face.
- **The shared-memory relay** (`shm_relay`): it needs the cooperative engine's shared memory, which is
  T4's.
- **Multilink** (`multilink::join_link`): T4's, built on U1 S1's face rows.

A build of the router core without these keeps them refused by name, as the router node's open refuses
what it does not carry today.

## 3. Steps, each landed alone

T5 depends on T1 (b) (the row's dependency column): the forwarder has to leave the tokio crate before a
second engine can hold it. So the first steps are the rest of T1 (b), each behind one of the seams of
section 2, and T5 proper starts at R5. Every step's size criterion is the same: every existing case of
`scripts/lib/capability_cost_gate.py` reads 0 or less against its parent (a move changes no
monomorphization the tokio build makes); a new case enters at its own reading. Each step's tests are
named; the routing layers (C1w, C1x, C1y, C1ax), E18 and Z8 run as lanes on the merged tree.

| Step | What lands | Accepted when |
|---|---|---|
| **R1** | `routing_region` into `wz-router-core`, unchanged, under a feature of its own (`routing-regions`), which the core's `routing-peer` and the tokio engine's `routing-accept` turn on; the tokio crate re-exports it at its path | size 0 on every case; its unit tests moved and run by name in `wz-router-core` (`routing_region::`); the census rows of `docs/zenoh-logic-as-sce-kinds/files.md` and S4 follow the move |
| **R2** | the locks: `LockFamily` widened as section 2 states, the tokio engine implementing it with `PlainMutex` and `PlainRwLock`; `route_cache` over it and, with it, `linkstate_routes` into `wz-router-core` under `routing-peer`, re-exported by the tokio crate at their paths; `FaceRouter` and its submodules take their locks from a family type parameter of the forwarder | a read of the route cache still shares its lock with every other read; size 0 or less on `capic-router-node`, `capic-default` and the routing cases; `route_cache::` by name in `wz-router-core` (`linkstate_routes` has no unit tests of its own; the routing layers exercise it); `router_forward::table_sharing_tests`, `table_sharing_pair_tests` and `egress_tests` by name; the census rows follow the move |
| **R3** | the wake, the dial-intent queue and the egress offload hook, each a router-core trait the tokio engine implements with what it uses today. Landed as one trait, `RouterEngine` (`wz-router-core/src/router_engine.rs`), the router's lock family widened by the three, so the forwarder names one engine; the dial queue is the engine's own, which the router only pushes to | size 0 or less on the same cases; `router_forward::face_watch_tests`, `egress_tests`, `fanout_io_tests` and the autoconnect tests by name |
| **R4** | the inbound seam: `FaceForwarder`'s router half becomes the router-core trait of section 2, over `F: FaceIo`; the accept loop calls it through the tokio adapter. Landed as `RouterInbound` (`wz-router-core/src/router_inbound.rs`); the adapter is `router_forward/face_forwarder.rs`. The group faces' ingress, the session authentication and the liveness report stay on the adapter, as section 2 leaves the group faces out of the first cut | size 0 or less; `router_forward::peer_network_tests`, `client_hat_tests` and `peer_differential_tests` by name; `wz-capi-core`'s `router_node::engine::port_tests` by name |
| **R5** | `FaceRouter` with its submodules and admin rows into `wz-router-core` (the move T1 (b) names), the tokio crate keeping `RouterForwarder = FaceRouter<TokioFace, ..>` and its adapter; the hosted handlers' self-echo queue moved off its thread-local (`HOSTED_ECHO`, whose fixed type is why `Hosted` keeps the tokio mutex and not the router's lock family) so that `Hosted` takes the family. Its first part (R5a) is landed: the queue keeps each refused sample as the redelivery it is owed, the owed deliveries of a route are held as `Any` as the owed sends are, and `Hosted` and the local namespace take the router's family. Its second part (R5b, first module) gives `RouterEngine` the runtime the node's link registry is kept on, the reassembly bound and the interceptors' clock, so the forwarder names none of the tokio crate's `link_registry`, `reassembly` or `interceptor_now`; the shared-memory relay is the router core's (`shm_relay`, under its `transport-shm`), over the router's locks, with the engine naming the reader it holds chunks through and handing the relay to a face as shared among threads (`RouterEngine::relay_holds`); a multicast group is held as the engine's `GroupTx` and pushed through `RouterEngine::group_push`, under the router core's `router-multicast-faces`; the CURRENT interest replies and the reading of a peer's role and name are the router core's (`linkstate_routes`). Its third part (R5c) is landed: the router and its unit tests are `wz-router-core`'s `router_forward`, over a test engine of their own (`test_engine.rs`, `test_session.rs`); the tokio crate keeps, in `router_forward/`, the adapter (`mod.rs`, `face_forwarder.rs`, `router_engine.rs`), `engine_face.rs` and the two test modules over its own write queue and links | size 0 on every case; the moved unit tests by name in `wz-router-core`; no source file under `wz-runtime-tokio/src/router_forward` but the adapter and `engine_face.rs` |
| **R6** | the cooperative `DirectFace` implements `FaceIo` behind a `router` feature of `wz-capi-coop`, writing each leg under the face's own send lock. Decided with it: the engine the router runs on is the router core's host family (`host_router`, under its `std`: the host's locks, wake and dial queue), which the router's own tests run on too, and the cooperative engine names only its side of it (its runtime, a send run where it is asked, its reassembly bound); no lock family is written twice. A face is a handle on its row, `CoopFace`, which the engine alone makes, for the router it owns: the engine declares the router before its rows, so the drop order, not a caller's promise, keeps every handle from outliving its row. The items of the face and of its engine under a feature of the router core are written under the core's own statement of that feature (its `links` metadata, read by `wz-capi-coop`'s build script), since Cargo unifies the core's features: the face lends what each reads, the counters an interceptor's drop is charged to are lent to the charge (`FaceIo::with_transport_stats`), the face is its own close target, a group's handle is G1's, and without this crate's `transport-shm` the relay holds no segment | the existing cases 0 (the feature is off in each); a new test in `wz-capi-coop` that installs `FaceRouter` over two cooperative faces and forwards a put from one to the other, run by name |
| **R7** | the cooperative read hands a router face's records to the inbound seam under the session's lock, and writes the legs from the plan after letting it go (section 2.4's lock order). It also carries what R6 left: the router's reads that wait for a face's place while they hold the tables (`RouterMessagesView::reading`, the close directory's `with_links`) take their place in that order; the count of a face whose link went before the router let go of it is read as none when it is retired (`message_reading`); and the relay's reader is the process's (`RouterEngine::shm_resolver` takes no router), so a session over a storage of the program's own is relayed through the process's until the router is handed the session's reader (T4) | a new size case `capic-router-node-coop` at its reading; a test that a slow face's legs never wait behind another face's I/O. The program's own session as a face of the router (its local entities in the router's tables) and `router_node::engine::port_tests` carried to the cooperative node moved to R8, as the core of the node's composition: R7's router routes between the session's remote faces |
| **R8** | the cooperative router node in the C ABI (the case of R7 as a library), with the program's own session as the router's local face, and the A5 reading of the router cells (`docs/router-fanout-cost.md`) on both engines | `router_node::engine::port_tests` carried to the cooperative node and run by name; the reading recorded in `deploy/engine_swap_perf.json`; the swap of `capic-router-node` waits for every router cell to be won (decision 5), otherwise for T8 |

R1 can start now: `routing_region` names no engine type and no seam. `route_cache` and
`linkstate_routes` hold the engine's locks (section 1.2, item 6), so they move with the lock seam, in R2. R2 and R3 can run beside each other; R4 needs
both; R5 needs R1 to R4. R6 needs only R5's types, so it can be written against R5's branch.

R7's read gate is zenoh's behaviour (parity), read against zenoh 1.10.2. A face whose messages fill
what the router holds for a destination with no room (`EgressBudget`) is not read until the router
lets it go (`RouterInbound::read_gate`); on this engine `CoopEngine::gate_face` holds the face back,
its walk serving the face's own time (`ReadInput::Serve`) and taking none of its input. zenoh holds
the source back by blocking: a message that may not be dropped waits for the destination's pipeline
up to `wait_before_close` (`io/zenoh-transport/src/common/pipeline.rs` @
`(self.status.waits.wait_before_close, None)`, `:910`; 5 s by
default, `commons/zenoh-config/src/defaults.rs` @
`wait_before_close: 5000000,`) on the thread that read it, inside the source
link's read loop (`io/zenoh-transport/src/unicast/universal/link.rs` @
`tokio::select! {`), so the source link is
not read meanwhile. Its lease is judged apart from the read: a task of its own marks the link timed
out when no batch was read for a lease (`link.rs:549-570`), and the read loop closes the link once
it looks again (`:531`). The router core bounds the hold as the blocked send is bounded: a
destination that took none of its oldest held message within `wait_before_close` is closed at the
router's tick, and the faces it gated are let go
(`crates/wz-router-core/src/router_forward/egress.rs:1160-1207`, `sweep_egress`). So under the
defaults (5 s against a 10 s lease) the source face outlives the hold in both; where
`wait_before_close` is set past the lease, the source face's lease ends it in both, this engine at
the face's own time while it is held back, zenoh when its read loop looks again.

### R8, re-split: the program's session as the router's local face

R8 lands in four steps, each alone. The node half of the cooperative router lives under
`wz-capi-coop`'s `router` feature, in `src/engine/router_role.rs`: no `wz-router-node` crate is
made, since the router has one user; it is split off when a second one appears.
`docs/design/tokio-engine-exit.md`'s decision 2 names no new crate for it.

| Step | What lands |
|---|---|
| **R8a** | Publish and subscribe. The session is the router's local face (`LOCAL_FACE`) with no thread of its own: each subscriber of the session that hears other nodes is a subscriber the router hosts (`CoopEngine::host_in_router`, at its declaration and, for those declared before, as the router is made), and what the router hands it under its tables' guard is kept (`LocalFace`) and handed to that subscriber's row alone by the session's own entry, with neither the tables' guard nor the session's lock held (`CoopEngine::hand_routed`), the router's wake rousing the reader (`RouterOwed::rouse`). The session's own put reaches its subscribers as without the router, and the router sends it to the faces (`CoopEngine::route_own_put`); a plain put is answered as the general publish's, as the tokio router node answers it. Once the router is made the session tells its faces nothing of its own (`EngineHalf::speaks_on_faces`): no declaration, retraction, replay, put, get or gossip list, so a face's peer is told one node's declarations under one numbering |
| **R8b** | Queryables and gets. Each queryable of the session that answers other nodes is a queryable the router hosts; what the router hands it is a query the router keeps (`hold_current_query`), copied and handed by the session's own entry to that queryable's row with nothing held, under a generation no link takes (`ROUTED_QUERY`): its replies go through the router's hold, a keep of it is a hold more, and the router's Final follows the callback's return and the last keep's release. The session's get holds a leg on the router (`ROUTER_PLACE` of the get's column, a place only the router build has) and asks the router by `local_get` once the session is let go of; what the router tells the session's local face of it (`attach_local_face`: its replies and its end) is read as a face's reply is and handed to the get's row by the session's own entry |
| **R8c** | Liveliness and matching: the session's tokens and liveliness subscribers through the router's local tokens, and a write filter's and a matching listener's verdict read off the router's tables |
| **R8d** | `router_node::engine::port_tests` carried to the cooperative node, the case `capic-router-node-coop` of the C ABI, and the A5 reading of section 3's R8 row |
| **R8e** | A write of the routing session addressed to one node (`publish-target`, by its options or its publisher's row) and a write filter addressed to one node. The router answers whether that one node declared a match (`FaceRouter::matching_to`), by what its face declared in a region the router brokers and by the entries the node declared under its own id in a mesh, as upstream's matching status counts a broker's faces one by one (`zenoh/src/net/routing/hat/broker/pubsub.rs` @ `self.face_hat(f).remote_subs.values())`) and a mesh's subscribers by the nodes that declared them (`zenoh/src/net/routing/hat/router/pubsub.rs` @ `fn remote_subscribers_matching(`); the addressed write is sent to that node's face alone, as that face's region is sent a write, when the answer holds, and to nothing otherwise (`FaceRouter::publish_to`, `FaceRouter::publish_shm_to`): the route upstream builds by destination face (`zenoh/src/net/routing/dispatcher/pubsub.rs` @ `fn get_data_route(`) narrowed to one, as `FaceRouter::local_get_to` sends a get to one. The session keeps the router's answer per node (`RoutedMatches`), which `Peers::declares_at` reads, and hands the router the node its publisher's row names (`CoopEngine::row_node`); the router's own face is no node's. Before it the router routed such a write by its key to every face and the filter matched nothing |
| **R8f** | A `namespace` on a cooperative node. It is the router's local face's alone, as upstream decorates the session's face and no other. Upstream's runtime makes the session's face with the ingress decorator around what the router sends the session and the egress decorator around what the session hands the router (`zenoh/src/net/runtime/mod.rs` @ `.new_session(Arc::new(ENamespace::new(ns.clone(), e_primitives)));`, `(face.state.id, Arc::new(Namespace::new(ns.clone(), face)))`); they put the session's keys under the prefix (`zenoh/src/net/routing/namespace.rs` @ `fn handle_namespace_egress(`) and take it off what the session is told, dropping what lies outside it (`fn handle_namespace_ingress(`), while a face to another node carries the keys as the router names them. The node's router is made under the namespace (`FaceRouter::with_local_namespace` in `CoopEngine::router_of`, as `wz-capi-core`'s router node makes its forwarder), and a node's links carry none (`CoopConfig::link_namespace`, as `CoopConfig::link_traffic_policy` gives them no gate), so each key is decorated once, at the session's face. Before it the open refused a namespace on a node (`PlanNotOpened::NotOnNode`), since the links that carry the session's decoration carry what the router forwards for the other nodes too |
| **R8g** | `aggregation/subscribers` and `aggregation/publishers` on the cooperative engine, a peer's, a client's and a node's. A subscriber that hears other nodes and that an aggregate includes stands on the aggregate's one declaration, as upstream's session joins it (`zenoh/src/api/session.rs` @ `.aggregated_subscribers`, `sub_state.remote_id = joined_sub.remote_id;`): the first one under it makes it and the last one retracts it (`s.origin != Locality::SessionLocal && s.remote_id == sub_state.remote_id`), as the tokio engine counts it (`crates/wz-runtime-tokio/src/session/mod.rs` @ `fn set_declaration_aggregation(`, `fn join_aggregated_subscriber(`). The declaration is a row of the session's one table of entities of its own (`ListenerKind::Aggregate`, under `wz-session-core`'s `declaration-aggregation`, which `open-plan` turns on, so a build that reads no plan carries none of it: the pico library's images (`wz-capi-pico`) turn on no `open-plan`, and their size moves by nothing): told as a subscriber on the aggregate under the id it took as it was made, calling nothing and heard by nothing, while the subscribers under it keep their rows, hear by their own keys and are told to no peer. Being a row, the replay tells it at its own place, so a face whose replay is under way is told it once whichever subscribers under it come and go, and a group, an Interest's answer and a transfer read it as they read any row. A publisher an aggregate includes asks no Interest of its own: the aggregate's Interest is a write filter of the aggregate's own, asked with the first publisher under it and ended with the last (`.aggregated_publishers`, `p.destination != Locality::SessionLocal && p.remote_id == pub_state.remote_id`), as the tokio engine's C ABI asks (`crates/wz-capi-core/src/faces.rs` @ `fn filter_ask(`), and each publisher's filter judges its matching by its own key from what the peers declare. On a node the router hosts the aggregate's row and none of the subscribers under it, and what the router hands that row goes to each subscriber under it whose key the sample's key intersects, by the session's own entry; a node's filters ask no face (R8c), so its publishers' aggregate asks nothing there. Before it a peer's or a client's plan read `aggregation/*` and declared each entity under its own key, and a node's was refused (`PlanNotOpened::NotOnNode`) |
| **G1** | A node's group as a face of its router, under this crate's `group`, which hands the router core its `router-multicast-faces`. The router holds each group the session joined as a handle on the group's row (`CoopHost::GroupTx` is `CoopFace`), handed over once both the router and the groups' rows are made (`Session::route_groups`, called from `Session::route_faces` and from the open between the joins and the groups' first steps), and sends it what it routes through the group's send part under the row's send place (`DirectFace::relay_to_group`, `GroupTx::relay`), as the session's own put on the group is sent. A Push or a Request a member sends is the router's to route (`DirectSink::routes_group_record`, `FaceRouter::route_mcast_ingress` and `route_mcast_ingress_request` with the member the read named), to the session it hosts, to the node's clients and on to the mesh, and is handed to the session by nothing else; the replies a Request draws are the router's to drop, as no face of it reaches the member that asked, which is upstream's arrangement too; every other record of the group is handed as before. The session's own put reaches its groups through the router alone (`Session::put_on_faces`, `Session::put_on_group_rows_held`). A node joins one group, as the tokio engine's router node does: a second is refused by its row (`admit_node_groups`) and by the plan's reader (`PlanNotOpened::NotOnNode("more than one multicast group")`). A node that governs its groups (`govern-multicast`) has them judged by its router's rules, both ways, the group's link told to the router as the join read it (`Session::tell_group_links`, `FaceRouter::set_mcast_group_link`), once both the router and the joins are made; the session's own chains judge nothing of a node's group, as its links give the router's sends no gate of their own. After each step of the group that a member came or went in, or declared something, the router is told the zids of the members that are routers and the keys the members' subscribers declared (`Session::tell_group_members`, `FaceRouter::set_mcast_group_members`, `set_mcast_group_subs`), read under the session's lock and told with it let go of: it elects the group's gateway among those routers and advertises those keys to its clients and the nodes it federates with. So `router` turns on `multicast-declarations`, each member's keyexprs read apart, as the tokio engine's `router-multicast-faces` does |
| **K1, K2** | The router core's key form for each face (`docs/design/router-face-key-form.md`): a node's router reads a peer's id of the dictionary its face's link holds (K1) and names each key it sends a face as that face's link names keys (K2), its tables keeping every key as text, so a cooperative node opens under every `key-wire-form`, with the key ids every node shares or without them (`tests::router_role::node_shared_key_ids::`, `a_node_opens_under_every_key_wire_form`). Before them a cooperative node's plan that stated a form other than `declared` was refused by name (`PlanNotOpened::NotOnNode`). The tokio engine's node still refuses both (`crates/wz-capi-core/src/drive/router_node.rs:481-485`), its router built without the dictionary; the refusal goes with that engine (section 7 of the design) |

What R8a to R8c leave: a token of the routing session reaches its own liveliness subscribers
as without the router (`liveliness-to-self`), apart from the router's count of the other nodes'
tokens on the same key; a token a face's peer told the session before the router was made stays
in that face's tables; a write filter of
the routing session holds nothing back, as the tokio router node's does, the router routing each
write by its own tables (one addressed to one node by that node's declarations, R8e); a session's groups are told what they were, and sent the session's puts by the router, which holds
them as faces (G1); a face's peer the session told its declarations before the router was made keeps them
beside the router's.

A put of the routing session, and a get's value, that lie in a buffer of shared memory are routed
as the buffer (`CoopEngine::route_own_put`, `CoopEngine::route_get`): the router sends each face
whose peer negotiated shared memory the buffer's descriptor and any other face its bytes
(`FaceRouter::publish_shm_with`, `FaceRouter::local_get_shm`, and `FaceRouter::local_get_to_shm`
for a get addressed to one node), as the session's own legs send them without the router. A
build with `router` and `transport-shm` carries the router core's shared memory for it
(`wz-router-core`'s `session-extshm`); `tests::router_role::routed_shared_memory::` runs it.

R8d's second landing: the C ABI opens a router on the cooperative engine. `router-node` selects
neither engine; on `os-host` it turns on `wz-capi-coop`'s `router`. The factory of the open plan
states a node for a plan whose role is one (`OpenPlan::node_role`: a router, or a peer or client
that keeps its south apart) as `CoopConfig::node` (`NodeAsk`: the south partition, the
timestamping and the runtime limits the plan read). A session whose config states a node makes
its router before it opens its links (`route_faces`, from `open_links_until`), built from the plan
as the tokio node's is (`FaceRouter::for_node_with_clock` over the engine's clock, the session's
limits, the south partition, and gossip's multi-hop where the build has gossip), so a router opened
through `z_open` routes from its first link. A node's plan that asks its router for what it does
not carry yet is refused by name (a second multicast group, row G1). The code of the C ABI that reaches the
tokio engine's node behind a session handle is built under `wz_tokio_node` (`build.rs`:
`router-node` on `engine-tokio`), and on the cooperative engine those doors reach the session as
any session. A node's traffic policy (`access_control`, `downsampling`, `low_pass_filter`,
`qos/network`) is its router's, both flows (`FaceRouter::set_interceptors`, from
`CoopEngine::router_of`), as the tokio engine's node installs it on its forwarder: what a face
reads reaches the router and not the session's receive, so the router's ingress rules judge it
before it is routed, and the router's egress rules judge what it sends on each face, which the
node's links then give no gate of their own (`CoopConfig::link_traffic_policy`), so a message
leaving a node is judged once; `tests::router_role::node_traffic_policy::` runs it. A node
opens under every key-wire form, with the key ids every node shares or without them: its router
reads a peer's id of the dictionary its face's link holds, and names each key it sends a face as
that face's link names keys (`FaceKeyForm`, `docs/design/router-face-key-form.md`);
`tests::router_role::node_shared_key_ids::` runs it. The tokio engine's node still refuses both,
its router built without the dictionary. A node's gossip is its
router's: its link-state names the node where its ports are reached from another host, as a
Hello names them (`CoopEngine::advertise_ports`, before each face the router holds, so a port
bound since rides the next list), and the nodes the router is told of that the gossip's
autoconnect admits are dialled at the session's turn, as the session's own gossip dials
(`RouterRole::autoconnect`, `CoopEngine::dial_router_named`), each named node ringing the
router's wake through the host engine's dial queue (`HostDialQueue`), as the tokio engine's
node has its forwarder's intents drained by its accept loop; `tests::router_role::node_autoconnect::`
runs it. The size
case `capic-router-node-coop` stands beside `capic-router-node` in the
router's swap (`deploy/engine_swap_perf.json`, a build marked `beside`, which the swap's cells do
not judge), under the tokio node's budget as its ceiling until it is read.

R8c's first landing: the routing session's write filters read what the other nodes declare off
the router (`FaceRouter::matching`, by the answers `RoutedMatches` keeps per filter key, asked
outside the session's lock each time the router tells its local face that its tables were
written), so their verdicts and matching listeners follow the router's tables, and the matching
status asks the router; a get addressed to one node is sent by the router to that node's face
alone (`FaceRouter::local_get_to`), a node no face reaches asked nothing. Upstream has no query
addressed to a node: every Query is routed by its key over each region's queryables
(`zenoh/src/net/routing/dispatcher/queries.rs` @ `pub fn route_query(&self, msg: &mut Request) {`).

R8c's second landing: each token of the routing session is a token the router holds as its own
(`FaceRouter::host_token`), and each liveliness subscriber an interest of the router's local face
(`FaceRouter::ask_local_tokens`, asked for the tokens alive whatever its history says, so it knows
which keys were alive when it asked); what the router tells of the other nodes' tokens is counted
per subscriber by key (`RoutedTokens`, as the tokio router node's local face counts them) and
handed to that subscriber's row by the session's own entry with nothing held. A liveliness get
holds a leg on the router: the tokens its tables hold are handed at once
(`FaceRouter::local_tokens_alive`), and a router above is asked for the rest
(`FaceRouter::ask_routers_current_tokens`), whose end ends the leg. A liveliness subscriber
declared before the router was made asks it with the history it was declared with, as upstream's
asks the session it is declared on (`zenoh/src/api/session.rs` @ `let known_tokens = if history {`),
and a key its faces told it alive then is counted and not told again (`RoutedLiveliness::heard`).

The duplication is for a time. What goes when the cooperative node takes `capic-router-node`'s
place (decision 5): `crates/wz-capi-core/src/drive/router_node.rs`, `router_node/engine.rs`
and `router_node/local_face.rs`. Of `wz-capi-core`'s `column.rs`, `deliveries.rs`,
`fan_undo.rs`, `held_job.rs` and the sinks of `faces.rs`, what the tokio router node is the
last user of goes with it; each is read again then against its other users (at this tip
`engine_port.rs` and `wz-zenoh`'s session reach some of them).

### R8d: the tokio node's port tests on the coop node

Each test of `wz-capi-core`'s `router_node/engine/port_tests.rs`, and where the coop node's
routing session is held to the same: **ported** (the test of `wz-capi-coop`'s
`tests/router_role.rs` that takes it), **covered by R8a-c** or **by a shared test** (the coop
session's own test, where the router role changes nothing of the path), or **not upstream's** (a
limit or a policy of the tokio node alone). The tokio tests are retired, and the file with them:
the six of shared memory went last, once the routing session routed its own buffer and a face's
as the buffer (`tests::router_role::routed_shared_memory::`). The ported tests run in the
router-role rows of `scripts/lib/nondefault-tests-gate.sh`, built with the planes each module needs
(`local-queryable` for a get of the routing session's own queryables, which answers them under
the session's `local-queryable` policy as without the router).

| port test | here | where |
|---|---|---|
| `a_node_holds_the_snapshot_its_open_hands_it` | not upstream's | The tokio node's open plan and its `routing-face-drive` policy; the coop node has no face-drive policy to hold. |
| `a_queryable_declared_through_the_port_answers_a_get_through_the_port` | ported | `routed_queries::the_routing_sessions_get_finds_its_own_queryable_and_another_nodes`; a face's query is R8b's `a_query_a_face_asks_reaches_the_routing_sessions_own_queryables`. |
| `a_node_with_no_entity_id_left_refuses_a_queryable_and_a_token` | ported | `routed_entities::a_routing_session_with_no_entity_id_left_hosts_nothing_in_its_router`; the refusal itself is `entity_tables::a_subscriber_that_finds_no_id_left_is_refused_and_lets_its_sink_go`. |
| `a_nodes_one_undeclaration_takes_the_entity_of_any_kind` | ported | `routed_entities::the_routing_sessions_one_undeclaration_takes_each_kind_from_the_router`; the tables' half is `entity_tables::one_undeclaration_takes_the_entity_of_any_kind_its_row_names`. |
| `a_group_whose_queryable_is_refused_retracts_its_event_subscriber` | ported | `routed_entities::a_group_whose_queryable_is_refused_on_the_routing_session_retracts_its_event_subscriber` (`HostedGroup` over the coop port). |
| `a_token_and_a_liveliness_subscription_through_the_port_tell_each_other` | covered by R8c | `routed_tokens::the_routing_sessions_liveliness_is_the_routers`; the session's own token is `liveliness::a_session_that_tells_itself_tells_its_own_subscribers_its_own_tokens`. |
| `a_liveliness_get_through_the_port_finds_the_tokens_alive` | ported | Into `routed_tokens::the_routing_sessions_liveliness_get_is_answered_by_the_router` (a token gone is found no more); the session's own is `snapshot::a_session_that_answers_itself_hands_a_snapshot_its_own_tokens`. |
| `a_matching_listener_through_the_port_follows_a_subscriber_of_the_other_node` | covered by R8c | `the_routing_sessions_matching_listener_follows_what_the_router_holds`. |
| `a_node_counts_its_own_subscriber_only_under_its_local_subscriber_policy` | covered by a shared test | `local::with_the_policy_off_a_filter_and_a_listener_count_none_of_the_sessions_own`: the router is asked of the other nodes alone (`MatchPlane`, `Locality::Remote`). |
| `a_write_filters_record_keeps_its_schema_and_words` | covered by a shared test | `entity_tables::a_filters_row_keeps_its_entitys_schema_and_words`. |
| `a_write_filters_undeclaration_through_the_port_retires_its_listeners` | covered by a shared test | `entity_tables::a_write_filters_undeclaration_retires_its_listeners`. |
| `a_listeners_undeclaration_through_the_port_waits_for_its_running_call` | covered by a shared test | `closure_drops::a_listeners_undeclaration_on_another_thread_waits_for_its_running_call`. |
| `a_face_watch_through_the_port_is_told_of_a_link_coming_and_going` | ported | `routed_faces::a_face_watch_of_the_routing_session_is_told_of_a_face_coming_and_going`. |
| `a_node_that_dials_a_node_holds_it_as_a_face` | ported | `routed_faces::a_routing_session_that_dials_a_routing_session_holds_it_as_a_face`. |
| `a_node_refuses_each_statement_by_name_and_takes_a_call_that_states_none` | not upstream's | The tokio node's refusal of wz's own statements; the coop session takes them (`get_target`, `link_sets`), and its routed get addressed to one node is R8c's. |
| `a_get_of_the_node_under_a_token_is_ended_by_its_cancel` | ported | `routed_queries::the_routing_sessions_get_under_a_token_is_ended_by_its_cancel`. |
| `a_get_of_the_registry_under_a_token_is_ended_by_its_cancel` | covered by a shared test | The client's get: `get::a_get_under_a_token_is_ended_by_its_cancel_through_the_fan_in_its_row`; the hub's kept query: R8b's `a_routed_query_the_session_keeps_is_answered_and_ended_by_its_release`. |
| `a_query_the_node_keeps_is_answered_and_ended_through_its_port` | covered by R8b | `routed_queries::a_routed_query_the_session_keeps_is_answered_and_ended_by_its_release`. |
| `a_latest_query_the_node_keeps_is_answered_at_its_end` | covered by a shared test | The client's consolidation: `get::a_latest_get_hands_each_key_it_held_after_its_final`; the keep: R8b's, above. |
| `a_query_the_registry_keeps_is_answered_and_ended_through_its_port` | ported | `routed_queries::a_query_a_face_keeps_answers_the_routing_sessions_get_and_ends_it`. |
| `a_latest_query_of_the_node_the_registry_keeps_is_answered_at_its_end` | ported | `routed_queries::the_routing_sessions_latest_get_hands_a_kept_querys_reply_at_its_end`. |
| `a_node_keeps_nothing_by_a_row_outside_a_call_and_refuses_once_closed` | covered by a shared test | `queryable::a_keep_outside_its_callback_is_refused`, `queryable::a_query_kept_past_its_session_holds_none_of_it`. |
| `a_chunk_published_through_the_port_reaches_a_shm_peer_as_the_chunk_and_another_as_bytes` | ported | `routed_shared_memory::the_routing_sessions_buffer_put_goes_to_each_face_as_that_face_negotiated`. |
| `a_get_of_the_node_sends_its_chunk_as_a_descriptor_to_a_shm_peer_and_as_bytes_to_another` | ported | `routed_shared_memory::the_routing_sessions_get_with_a_buffer_goes_to_each_face_as_that_face_negotiated`; a get addressed to one node is `the_routing_sessions_get_with_a_buffer_addressed_to_one_node_goes_as_its_face_negotiated`. |
| `a_get_with_a_chunk_is_ended_by_its_owner` | ported | `routed_shared_memory::a_get_with_a_buffer_is_ended_by_its_owner_whichever_side_asks` (the routing session asking, and a face asking the routing session's own queryable). |
| `a_queryable_and_a_subscriber_of_the_node_read_the_chunks_a_shm_peer_sends` | ported | `routed_shared_memory::a_faces_buffer_put_reaches_the_routing_sessions_subscriber_as_the_buffer`, `a_faces_get_with_a_buffer_reaches_the_routing_sessions_queryable_as_the_buffer`. |
| `a_get_of_the_node_reads_the_chunk_a_shm_peer_replies_with` | ported | `routed_shared_memory::a_faces_reply_with_a_buffer_reaches_the_routing_sessions_get_as_the_buffer`. |
| `a_reply_of_the_nodes_queryable_in_a_chunk_reaches_a_shm_peer_as_the_chunk_and_another_as_bytes` | ported | `routed_shared_memory::the_routing_sessions_reply_with_a_buffer_goes_to_each_face_as_that_face_negotiated`. |
| `a_nodes_undeclare_returns_with_the_callback_let_go_of` | covered by a shared test | `local::an_undeclare_returns_after_its_call_on_another_thread_and_the_drop`. |
| `an_undeclare_inside_a_delivery_of_the_node_returns_at_once` | ported | `routed_entities::an_undeclare_inside_a_routed_delivery_returns_at_once`; a delivery of the session's own is `closure_drops::an_undeclaration_inside_a_callback_returns_at_once_and_the_running_call_lets_go`. |
| `an_undeclare_inside_another_sessions_callback_waits_for_the_call` | covered by a shared test | `local::an_undeclare_inside_another_sessions_callback_waits_for_the_call`. |
| `the_node_lends_a_subscriptions_key_as_its_own_literal_until_it_is_retracted` | covered by a shared test | `entity_tables::a_key_handed_as_a_borrow_is_kept_in_the_sessions_own_row`, `held_keys::a_subscribers_row_is_the_one_holder_of_the_declaration_its_key_is_named_by`. |
| `the_node_lends_a_queryables_key_as_its_own_literal_until_it_is_retracted` | covered by a shared test | `entity_tables::a_key_handed_as_a_borrow_is_kept_in_the_sessions_own_row`, `held_keys::a_queryables_row_is_the_one_holder_of_the_declaration_its_key_is_named_by`. |

### R9: the zenoh API's router on the cooperative engine

R8 made the node the engine's and opened it through the C ABI. The zenoh API (`wz-zenoh`) on the
cooperative engine (`engine-coop`) opens the same node from the same plan. It is row 14 of the
table of T7 in `docs/design/tokio-engine-exit.md`, and the router's swap waits on it twice: the swap
names the package `zenoh` among its builds (`deploy/engine_swap_perf.json`), whose default engine
cannot move while `mode: "router"` is refused on the engine it would move to, and Z8's files that
open a router cannot be read on an engine that opens none.

What stands below the facade, and is the engine's alone:

- The factory of the open plan states the node. A plan whose role is a node
  (`OpenPlan::node_role`: a router always, a peer or a client that keeps its south apart and fits
  one) becomes `CoopConfig::node` in `PlannedOpen::of`, and the session makes its router before it
  opens a link (R8d's second landing).
- What a node's router does not carry is refused by name: a second multicast group, by the
  factory (`PlanNotOpened::NotOnNode`). A node opens under every `key-wire-form`, with the key ids every
  node shares or without them, its router naming each key it sends a face as that face's link
  names keys (`FaceKeyForm`, `docs/design/router-face-key-form.md`).
- Every entity of the session is the router's local face's (R8a to R8g) inside the engine: the
  port the facade declares, publishes and asks through is the one a peer's session uses, so no
  door of `coop_engine.rs` names the router.

So the facade's part is the build, the open and its words.

**The feature.** `engine-coop` turns on `wz-capi-coop/router`, and the facade has no feature of its
own for it. Upstream's crate opens a router whatever its features, and the tokio arm carries the
node in every build (`wz-capi-core`'s `router-node` in its dependency). A feature of the facade's
own would make a build of this engine that refuses `mode: "router"`, a difference from upstream
for a choice no program written against upstream can state. Of what `router` implies, `listen`,
`timestamping` and `host-locators` are `engine-coop`'s already; it adds the router core, the
routing graph and the node's clock to the build. No size case builds the package, so no budget
moves; the rust-api swap's cells are read on it (T7).

With it `CoopBuild::CARRIES.router_node` holds in every build of the facade on this engine. Two
readers follow it: `OpenPlan::node_role`, and `OpenPlan::refuse_uncarried_south`, which the
facade's open already calls with the constant.

**The open**, by what the document states:

| document | without the router | with it |
|---|---|---|
| `mode: "router"` | refused by the mode | opens as a node, its open held for `scouting/delay` in full |
| a router that joins a multicast group | refused by the mode | opens, the group a face of its router |
| a router that joins two multicast groups | refused by the mode | refused by name: the router holds one group as a face |
| a router under a `key-wire-form` other than `declared` | refused by the mode | opens, each face's keys named in its link's form |
| a router handed `zext/key-ids` | refused by the mode | opens, reading and naming a key by its id where a link is `shared` |
| a peer or a client whose `gateway/south` names subregions and that fits a node | refused by `gateway/south` | opens as a node of its role |
| a peer or a client whose `gateway/south` names subregions and that fits none | refused by `gateway/south` | the same refusal |
| a peer or a client that states no subregion | a session | the same session |

The refusal by the mode does not go: it becomes a statement of what the engine's build carries. A
router opened on an engine that carries no node would announce the role and forward nothing, so
the open refuses `mode: "router"` when `CoopBuild::CARRIES.router_node` does not hold, by one
function of the mode and the constant, which a test calls with each value. In the facade's builds
the constant holds; the function is what keeps a build that lost the feature from the silent
fallback.

A router's open is held for `scouting/delay` in full, whatever it reached, as upstream's router
start ends and as the C ABI's open on this engine holds it (`wz-capi-c`'s `ScoutedPlan`,
`OpenPlan::dial.router_hold`). The facade's open on this engine runs no scouting to connect by and
no start window for a peer; those are not this step's.

**What a node's session answers that this step does not change.** The runtime admin space is the
engine's own (`wz-capi-coop/admin-space`), declared under the session's role, so a router answers
its root, its `config` and its entity legs under `@/<zid>/router/**`. Its `linkstate` leg reads the
session's gossip and its routes are not answered (`successors` is empty); what a router's graph
and routes answer is read by Z8's `adminspace` file on this engine and owed from there.

A node's traffic policy is its router's, both flows (R8d's second landing). A rule that names
`interfaces` is matched against the subject of the face's link (`CoopFace::with_link_subject`),
which holds the NICs the link's stack names for its local address, read when the link is made
(`link-interfaces`, `docs/design/coop-link-interfaces.md`), as the tokio engine resolves them
as the link opens (`crates/wz-runtime-tokio/src/link_interfaces.rs`, `ip_link_subject`). So a
node's rule narrowed to the loopback NIC governs a face over loopback and one narrowed to another
NIC does not (`tests::access_rules_host`,
`a_nodes_rule_narrowed_to_the_loopback_nic_governs_a_face_over_loopback_alone`).

**Tests**, in `api::session::coop_engine::tests`, which the legs
`zenoh:api::session::coop_engine::` of `scripts/lib/nondefault_test_legs.toml` run by the module:

- a router opens, and a put and a get of one client reach the subscriber and the queryable of
  another through it; turned red by an open that leaves `CoopConfig::node` unset;
- the router's own subscriber hears a client's put and its own queryable answers a client's get;
  turned red by a session that is not the router's local face;
- CONTROL: `mode: "router"` is refused by name for a build that carries no node, and taken for
  one that does, by the function of the mode and the constant;
- a router that joins two multicast groups is refused by name and opens nothing;
- a router and two clients, each handed the same `zext/key-ids` under `shared`, route a put on
  the key the dictionary names (`shared-key-ids`); the first test is its CONTROL under
  `declared`;
- a router's open is held for its `scouting/delay`, and one that states a delay of zero is not.

**Z8 on this engine.** The test bridge of `scripts/lib/z8_upstream_suite.py` builds upstream's
tests over `wz-zenoh` with its default features, which is the tokio engine. An engine arm reads
the same files on the cooperative one:

- `--engine coop`, an argument of `measure` as it is of the host comparison's examples, so one
  script has one switch for its engine. The generated manifest names `zenoh` without its default
  features and with `engine-coop` and the two transports the default gives (`transport_tcp`,
  `transport_udp`). The control of upstream's own crates (`Z8_STOCK`) has no such arm.
- A build that selects both engines runs the tokio one (`wz-zenoh`'s `build.rs`), and one
  dependency on `zenoh` with its default features anywhere in the graph selects it. So every
  member that names `zenoh` states the arm's features or none (the ecosystem crate's rows, the
  helper `zenoh-test`, which upstream's workspace gives none). On either arm the bridge reads the
  graph of every row (`cargo tree`, the package and features the row is built with) before it
  compiles the first, and one whose `zenoh` does not resolve with the arm's engine alone stops
  the measurement with no report: a report of one engine is never a reading of the other.
- The arm writes under a directory of its own (`target/z8-suite-coop`) and is graded against a
  table of its own, `docs/z8-expected-coop.tsv`, by `z8_expectation_gate.py --engine coop --check`.
  The report names its engine in its first line, and the gate grades none of a report that names
  another, or none. The table has the rows of `docs/z8-expected.tsv`, each `unmeasured`: the gate
  reads a measurement of such a row as a note that says what to set, never a failure, so the
  first run of the lane is the reading and the rows are set from it.
- The lane is its own, Layer Z8c, under Layer Z8's opt-in and dealt into the same shards
  (`WZ_Z8C_PART`; hosted, the job `z8c-upstream` of `nightly.yml`). As legs of Layer Z8 the arm
  would have shared that lane's key, verdict and time: a row set here would run the tokio arm again,
  and a red here would read as a red of the arm the swap is compared with.

The rows that open a router are the reading the swap waits for; the rest are row 13 of T7's table
(the cooperative variants before the default moves), read by the same arm.

**Accepted when.** The tests above pass by name in the leg's build, in place of the test that held
the refusal by the mode; both Z8 modules' selftests pass with the arm; the lane's first reading of
the arm is recorded in its table. The swap itself stays decision 5's.

### R10: a leg waits for a face's place

| what a routed message does on its way out | before | after |
|---|---|---|
| `CoopFace::try_send_network_message_qos`, `try_send_encoded_push_qos` | tries the face's place; held by another thread, it answers "no room" and asks the place to tell the router as it is let go | waits for the place, as every other call of the router on the face does (`CoopFace::read`) and as the session's own sends do |
| the router on "no room" (`credited_send_shared`) | copies the Put into a message of the face's own, holds it in the face's queue under its lock, and every later Put to the face goes behind it | the same, for a link whose socket and ring are full, and for nothing else |
| the place's holder as it lets go | wakes the router's loop, which takes the tables and sends what was held, encoding each message again | nothing |

A place is held while one message is written into its link's ring and, at most, the ring into the
socket with no wait: no link of this engine waits for room inside a send
(`SessionRuntime::LINKS_WAIT_FOR_ROOM` is false, `StreamLink::wait_for_room` answers at once), so a
held place is another thread's write of a message or so and never a slow peer. Read as "no room" it
put the face in congestion for as long as the owners of the other faces kept writing to it, which is
all the time once several of them route to one subscriber: each thread then copies, queues, wakes the
loop and takes the tables where it had one message to write.

Read by a probe on a shared host (n publishers of 8 B and n subscribers of one key, the router on n
quiet cores of pc6, the same binary but for the change), messages routed a second:

| owners read the faces (`concurrent-reads`) | 1 core | 2 cores | 4 cores |
|---|---:|---:|---:|
| the place tried | 1.9 M | 2.0 to 2.2 M | 1.8 to 2.3 M |
| the place waited for | 1.8, 2.0 M | 4.7, 4.6 M | 8.8, 5.0 M |
| one thread reads (no `concurrent-reads`), the place tried | 2.1 M | 2.7 to 3.4 M | 3.7 to 4.5 M |
| the tokio engine | 1.1 M | 1.9 to 2.3 M | 2.0 to 3.2 M |

No cycle comes of the wait: the router calls a face with no place of another face held and nothing of
the session's (`HoldRank`), and the code a place's holder runs, a link's send, calls no router.

The place's notice (`FaceSite::watch_room`, `ask_room`, the waker and its bit) had this one reader
and goes with it. A link's own room is told as before, by the read that wrote what the link owed
(`Session::owe_router_room`).

### R11: the swap, and the reading that decides it

The swap moves every zenoh-c build with `router-node` onto `os-host`: the `[engine]` rule of
`deploy/wz-config.toml` goes, so a zenoh-c build names `os-host` whatever it carries;
`capic-router-node`, `capic-default`, `capic-default-ext` and `statement-capic-shm-arm` are
graded there; `capic-router-node-coop`, the build beside `capic-router-node` until then, goes;
`engine-tokio` leaves `wz-capi-c` with the code under `cfg(wz_tokio_node)` (row S2 below). It
waits for the router swap of `deploy/engine_swap_perf.json` read whole, every cell
won (decision 5 of `docs/design/tokio-engine-exit.md`); `engine_swap_perf_gate.py` fails a router
build on the cooperative engine while a cell is neither read nor marked `unread`, and holds the
swap short of WINNING while one is marked.

The cells, as the table holds them (`bx --checks router-engines --source coop=<commit>`: the tokio
arm built from c2bb188628, the last commit with the tokio engine, and the cooperative arm from the
commit named, in one run, two arms alternating on one host, the sides placed by
`scripts/host-bench/cpu_layout.py`'s plan `routed`):

| Cell | Now | What the host must give |
|---|---|---|
| fan-out to 1 subscriber, router 8 B, multi-hop | won (pc5, 5 repetitions) | the plan's smallest tier: client, server and router a core each, beside the system's core |
| heap peak | won (pc5) | the same |
| core scaling, 1 core | not read | the same |
| fan-out to 16 subscribers, throughput and CPU per message | not read | the subscribers' side 3 CPUs at the least, in whole cores (`fanout_floor(16)`): 5 physical cores with two threads a core (system 1, client 1, server 2, router 1), 8 without SMT |
| core scaling, 2 cores | not read | a router side of 2 physical cores (`scaling_cpus`, one CPU a core): 5 physical cores with SMT, 7 without (a role of one thread takes a second core, `MIN_ROLE_CPUS`) |
| core scaling, 4 cores | not read | the tier `(2, 2, 4)`: 9 physical cores |
| core scaling, 8 cores | not read | the tier `(2, 2, 8)`: 13 physical cores, the system's among them |

So one run reads every cell on a host of 13 physical cores or more (a fan-out cell is placed on
its own, in the first tier that holds its floor), none of them busy with another run, under the
command's `only_on = ["measure"]` and `quiet-measurement`. The hosts that measured the first
reading gave the router's side one physical core, so they read the first three rows alone. Each
cell not read is marked `unmeasured` in the table with why, so the swap does not move before it is. Cells may come from different runs, each on one host with its layout
recorded; a scaling cell of `N` cores from a host of fewer is skipped, never read short.

The cooperative router reads its faces on the pool of owners (decision 6), whose width is the CPUs
its affinity holds (`crates/wz-capi-coop/src/engine/owners.rs`, `width`, over
`sched_getaffinity`), at most 16 and at least the preset's `READ_TEAM`: a scaling cell of `N`
cores runs `max(N, 2)` owners, so it reads the
pool and not one engine thread. The fan-out to 16 and the scaling cells are the ones decision 6
names as lost by construction on one engine thread; read on the pool, they decide whether the swap
is T5's or waits for T8.

### What the router's swap still owes

Found while the client and peer builds of `wz-capi-c` moved onto the cooperative engine (T6 of
`docs/design/tokio-engine-exit.md`), which leaves the router to this step. Each row is closed by
the test it names turning green on the cooperative build, or by the code it names leaving.

| Row | What | Closed when |
|---|---|---|
| **S1** | a router whose document states an empty `listen/endpoints` and nothing to dial opens on the tokio node (`Z_OK`), as zenoh's does, and was refused on the cooperative node with `Z_ENETWORK` (-4) | closed, by the build and not the node: the form read had no `listen-in-background`, under whose policy alone the cooperative engine starts a peer or a router with nothing to open, as zenoh's does (`starts_alone`, `crates/wz-capi-coop/src/engine.rs`); the zenoh-c default carries it. The router row of `a_peer_or_router_with_no_endpoint_opens_alone_and_hears_itself` runs where the build carries the policy, and `a_router_with_nothing_to_open_ends_its_open_without_listen_in_background` holds the form without it to zenoh-pico's refusal |
| **S2** | the tokio router node's share of the zenoh-c doors, the code under `cfg(wz_tokio_node)` (`router-node` with `engine-tokio`, set by `crates/wz-capi-c/build.rs`): 108 sites in 12 files, `publisher.rs` 22, `session/tokio_engine.rs` 22, `querier.rs` 18, `advanced_plane.rs` 17, `advanced.rs` 11, `group.rs` 5, `keyexpr.rs` 5, `matching.rs` 3, `build.rs` 2, `shm.rs`, `switch_doors.rs` and `get.rs` 1 each | closed at the router's swap: the cfg is gone from the crate with the tokio arm (`session/tokio_engine.rs`, `engine-tokio`, the `wz-capi-core` and `wz-runtime-tokio` dependencies); the publisher, querier, advanced publisher and group handles hold the cooperative engine's state alone, and the tokio node's router tests run on the cooperative build under `router-node` (`publisher.rs`, `querier.rs`, `tests/it/files/session_roles.rs`) |
| **S3** | the plugins a document names: the tokio node's door answered `plugins` and its leaves honoured, and its sessions hosted none. Its session stated the host (`SessionReach::plugin_host`) without its open being checked, and neither `wz-capi-c` nor `wz-capi-core` had a call that loads, starts, stops or reports a plugin | closed, by the answer and not by a host: the library hosts none, as zenoh-c's does. zenoh-c takes zenoh with `default-features = false, features = ["internal"]` and no feature of it turns on zenoh's `plugins`, behind which the loader and the admin space's `plugins/**` and `status/plugins/**` are compiled, so a plugin is zenohd's to open, and here `wz-zenoh`'s (`plugin-dynamic-loading`) and the storage host's of `wz-ap-demo`. The door answers the section and its leaves declared and not honoured (`a_key_this_librarys_engine_drops_is_not_answered_honoured`, `the_door_tells_apart_paths_no_index_of_the_enumeration_reaches`, `crates/wz-capi-c/src/config_surface.rs`) |
| **S4** | `routing/interests/timeout`: no engine acted on it. The tokio node's door answered it honoured, and its router waited the interest broker's own ten seconds whatever the document stated (`FaceRouter::set_interest_timeout` had no caller there) | closed: the open plan hands the wait on, upstream's ten seconds where the document states none (`OpenPlan::interest_timeout`), to the node's router (`NodeAsk::interest_timeout`) and to the session's own liveliness get (`CoopConfig::interest_timeout`), which it ends with no reply where no peer has ended it and its own timeout is later (`a_snapshot_nobody_answers_ends_silently_at_the_documents_wait`, `crates/wz-capi-coop/src/tests/snapshot.rs`). The door answers the key honoured in a build with `liveliness-get` or `router-node`, and declared and not honoured in one that asks no such interest (`a_key_this_librarys_engine_drops_is_not_answered_honoured`) |

## 4. Open questions

- **Where the inbound trait lives.** The router core is the natural home (the router is its only
  implementor), but the accept loop's non-routing forwarders (`NoOpForwarder`, the API's) implement
  `FaceForwarder` too. R4 splits the router's half out rather than moving the whole trait; whether the
  rest retires with the tokio engine or becomes the cooperative engine's is T6's question.
- **`no_std` for the forwarder.** Decided by R5: the router core's `routing-peer` build stays
  `no_std`, and `FaceRouter` is the core's `router` feature, which turns on a `std` feature of the
  core (its threads, clock and collections). No pico preset and no MCU image turns it on, which
  `router_reach` of `scripts/lib/tokio_exit_ratchet.py` holds (decision 2).
- **The per-face read in parallel.** Section 2.4 runs receive in parallel across faces by
  `concurrent-reads`. Which of the forwarder's table writes are safe under that read (the forwarder
  takes the tables per frame, `docs/router-fanout-cost.md` row 4) is R7's to show, by test.
