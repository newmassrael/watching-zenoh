# Target architecture of the AP presets

Status: design, 2026-11-28.

Every figure is either READ from a committed table (named where it is used) or COUNTED from the
source of this tree and of the pinned upstreams, and says which. It applies to the
application-processor side what `docs/c-abi-architecture.md` applies to the C ABI library (its
principles P1 to P12 hold here unchanged), and it rests on the decisions of
`docs/c-abi-engine-and-memory.md` (E1: one sans-I/O engine; E2: thin, interchangeable drivers),
on the table set of `docs/c-abi-l3-tables.md`, on the seam of `docs/zenoh-api-on-the-engine.md`
and on the gate of `docs/ap-superiority-matrix.md`. The goal it serves is the owner's: wz is an
extensible framework, zenoh, zenoh-c and zenoh-pico are its presets, and every cell of every
preset's comparison is won (size by area, performance, RSS, allocations after open) by the
long-term correct structure, cost not counted.

The AP side is three presets over one engine today: the zenoh-c drop-in (`wz-capi-c`), the Rust
API drop-in (`wz-zenoh`, package `zenoh`) and the router (`wz-ap-demo` in its router mode, the
router pair of the matrix), all on the tokio engine (`wz-capi-core` over `wz-runtime-tokio` over
`wz-session-core`) when this survey was taken; `wz-zenoh` has since gained an `engine-coop` arm
beside its default `engine-tokio`.

## 1. What is measured, and what is read

### 1.1 The AP matrix (read)

`deploy/ap_superiority.json`, the first full reading of decision D13 (69 rows filled, none WIN at
the time; the store's `debt-ap-presets-behind-upstream`). A ratio is wz's cost over upstream's
(upstream's figure over wz's where more is better), so above 1 is wz behind; the figure given is
the bound the table holds the row at.

| aspect | cells | wz against upstream |
|---|---|---|
| throughput, Rust API pair | `api/thr` p2p and r1, 8 to 65,536 B | upstream 1.4 to 5.2 times the messages per second |
| CPU per message, Rust API pair | the same | 1.5 to 5.5 |
| router throughput and CPU | `router/thr/r1` | 1.6 to 3.4 |
| router fan-out | `router/fanout/r1` 1 and 16 subscribers | 3.6 at 1; 35.8 (messages) and 21.3 (CPU) at 16 |
| router scaling | `router/scaling/r1` 1, 2, 4, 8 cores | 7.4, 2.9, 1.5, 1.6 |
| multi-hop | `router/multihop/r2` | 4.0 throughput; latency WIN |
| session open | `api/open` p2p, r1 | 3.2, 1.6 |
| heap peak | `api/heap/p2p`, `router/heap/r1` | 2.0, 3.5 |
| RSS | the `thr` and `fanout` rows; `idle` | up to 1.375; idle router WIN, idle peer 1.09 |
| latency | `lat` | WIN on p2p and through the router; through r1 for the API pair TIE (1.0 to 1.03) |
| size | `size/bin` | router binary WIN; `z_put` 1.028 |
| completeness | `complete` | 4 test files, 31 example scenarios and 1 configuration key short |

Not in the matrix: a cell for the zenoh-c drop-in (its pair would be upstream's zenoh-c examples
linked against `libwz_capi_c` and `libzenohc`; Layer C1cc grades its tests, not its costs); an
allocation cell (allocations per operation after open; only the heap peak is read); and the
large sample, held apart by `debt-ap-large-sample-latency-behind-upstream` (a 4,000,000-byte
sample about ten times upstream's one-way latency, both ends contributing about 5 ms). The
cells `flows`, `query` and `churn` have no harness yet (section 8 of the matrix note).

### 1.2 The layers by lines, against upstream (counted)

No AP library has been read by area the way the size ledger reads the pico library
(`docs/c-abi-architecture.md`, section 5 step 1), so the first reading of the structure is of its
source. Lines are code lines: no comment, no blank line, no test module or test file, counted at
this tree and at the pinned upstreams (zenoh 1.10.2, zenoh-c 1.10.2). They are a proxy for where
a layer holds work, not a size; wz's sources carry more commentary than upstream's, which the
count leaves out. Step S0a (section 6) replaces this table with bytes by area.

| layer | wz: crate and part | wz lines | upstream: part | upstream lines |
|---|---|---:|---|---:|
| C façade | `wz-capi-c` | 26,125 | zenoh-c `src/` | 13,211 |
| Rust façade | `wz-zenoh` | 25,532 | `zenoh/src/api` | 12,672 |
| of which the session handle | `crates/wz-zenoh/src/api/session.rs` | 14,694 | `zenoh/src/api/session.rs` @ `pub fn zid(&self) -> ZenohId {` | 3,266 |
| a session model between the façades and the routing | `wz-capi-core` `faces` 6,954, `wz-capi-port` 4,781, `wz-runtime-tokio` `session/` 9,686 | 21,421 | none: its facts are the API session's and the routing tables' | 0 |
| routing: dispatcher, hats, route memos, interests, link state, gossip | `wz-runtime-tokio` `router_forward` and the modules it computes through | 15,308 | `zenoh/src/net/routing` | 15,589 |
| open, accept, the faces' lifecycle, reconnect, scouting's glue | `wz-capi-core` `drive` 5,894 (its router node 2,159 of them), `wz-runtime-tokio` 15,214 | 21,108 | `zenoh/src/net/runtime` 3,546, the transport managers 1,783 | 5,329 |
| links and their pipelines | `wz-runtime-tokio` | 16,354 | `io/zenoh-link*` | 9,487 |
| the configuration's reading | `wz-runtime-tokio` `zenoh_config` and `config` | 9,177 | `commons/zenoh-config` | 3,081 |
| host services: storage, plugins, interceptors, authentication stores, the advanced publisher's host | `wz-runtime-tokio` | 8,898 | `plugins/` 6,151; the interceptors are in the routing above | 6,151 |
| the router program | `wz-ap-demo` (the demo's roles included) | 21,661 | `zenohd/src` | 259 |

The transport (establishment, lease, sequence numbers, batching, fragmentation) is not a row:
it is `wz-session-core`'s, shared with the pico presets and the MCU images, against upstream's
`io/zenoh-transport` of 14,614 lines.

Read together: the routing is at parity by lines. The excess is in the two façades (twice
upstream's each), in a session model upstream does not have as a layer (21,421 lines), in a
second face lifecycle (21,108 against 5,329), in the links (1.7) and in a router program of
21,661 lines where upstream's is 259 lines over its library.

## 2. The layers today

```
  Rust program                                   C program (zenoh-c ABI)
     │ zenoh::*                                     │ z_* / zc_* / ze_*
     ▼                                              ▼
  wz-zenoh: Engine::Tokio | Engine::Router       wz-capi-c: holders Registry | Node | NodeLiveliness
     │            wz-capi-port (SessionEngine, held queries, sinks, cancellation)
     ▼                                              ▼
  wz-capi-core:  SharedSession (client, peer)       │  RouterState (router, or a node with a south)
     │  one TokioSession per face                   │  RouterForwarder
     ▼                                              ▼
  wz-runtime-tokio: Session<R, T, Unicast>          │  Tables: hats by region, faces (FaceRuntime)
     observer: application tables, peer tables,     │
     gets; deferred fires; holds; interceptors      │
     ▼                                              ▼
  wz-session-core: SessionLinkActions (transport machine, sn, lease, batching, reassembly)
     ▼
  wz-runtime-tokio links and writer tasks; accept loop, session open, reconnect; wz-capi-core drive
```

What each layer holds, read from its fields:

- **The façades.** `wz-capi-c` keeps, per entity, a holder that branches on the session model
  (`SubscriberHolder` in `sub.rs`: `Registry { shared, id }`, `Node { forwarder, id }`,
  `NodeLiveliness { node, id }`; `QueryableHolder`, `QueryRoute`, `HeldRoute`, `MatchTarget`,
  `SampleTarget` alike) and a copy of the entity's key (`DeclaredKeyexpr`); its session handle
  is `SessionHandle::Registry | Node`. It names `wz_runtime_tokio` 295 times in 33 of its 60
  files. `wz-zenoh`'s session is `Engine::Tokio(SessionState) | Engine::Router(RouterEngine)`
  (`crates/wz-zenoh/src/api/session.rs`, named 94 times in that file), and its `SessionInner` keeps nine lists under
  nine locks of what the session declared (subscriptions, publishers, queryables, queriers with
  their queries, pending queries, matching listeners, tokens, transport and link listeners) for
  its close to let go of; the node arm keeps a key table of its own (`RouterKeys`) and an id
  counter.
- **The port** (`wz-capi-port`). The vocabulary an ABI and an engine both name: ids, callback
  factories, the held query (`HeldSlab`, `lodge`), cancellation, `SessionEngine` as a trait
  object. `wz-capi-core` implements it twice: for the registry (`engine_port.rs`) and for the
  node (`drive/router_node/engine.rs`, with its own subscription table and periodic jobs).
- **The face registry** (`wz-capi-core::faces::SharedSession`, client and peer). One
  `TokioSession` per face, and a declaration store replayed onto each face as it comes up:
  `SubEntry`, `QblEntry`, `TokenEntry`, `LiveSubEntry`, `MatchEntry`, `FilterEntry`,
  `DeclWatchEntry`, `GroupEntry`, a `SessionTables<CoreRows, Heap>` for keys and entity ids, and
  per face a `FaceEntry` with eight declaration slots holding that face's handle of every
  entity. The face set is kept four more times for the senders (`face_set`, `face_slots`,
  `face_epochs`, `TransportsCell`). Routing for these modes is the registry's own fan over the
  faces with a write filter per face.
- **The node** (`wz-capi-core::drive::router_node::RouterState`). The region-hat forwarder of
  the runtime run by its face loop, with the node's own face for liveliness held by a thread of
  its own (`local_face.rs`: the tokens of the other faces, the node's own, and per subscriber the
  keys it counts alive) and the port's engine state.
- **The per-face session** (`wz-runtime-tokio::session::Session<R, T, Unicast>`). The transport
  bundle (`SessionLinkActions`) and, beside it, an `ApplicationLayerObserver`
  (`wz-session-core/src/observer.rs`: the application's registries, the peer's tables, the gets
  pending on the peer) under the runtime's mutex, a `DeferredFireQueue` through which every
  callback is staged and run after that mutex is let go, and per face: the queries held past
  their handler (`final_holds`), a refcount of the publishers' interests
  (`matching_interests`), the admin space's cache, the egress and ingress interceptor chains,
  the aggregation and its aggregated subscribers, the node clock, the session policy.
- **The routing** (`wz-runtime-tokio::router_forward`). `Tables`: the hats by region (client,
  peer, router, broker; `docs/peer-region-hats.md`), the faces (`RouterFaceState`: the face's
  run time, its peer's zid, its graph link, its alias table), joined links, the node's hosted
  declarations, the future-interest stores, the tokens advertised by region, the node's own
  interests and the mesh's declaration ids; published as versions to the data path
  (`docs/router-table-snapshots.md`). A router face is a `SessionLinkActions` and the face's
  egress queues (`face_runtime.rs`), not a `TokioSession`: the router path already holds a face
  as transport only.
- **The transport** (`wz-session-core`). Establishment, lease, sequence numbers, batching and
  reassembly as the sans-I/O machine every engine drives; shared with the pico presets.
- **The drivers.** `wz-capi-core`'s `drive` (dial and listen phases, scouted peers, late binds,
  groups) for the registry; `wz-runtime-tokio`'s `accept_loop` (`peer_loop_shared`) for the node
  and the demo; `session_open`, `session_glue` (the drive loop of a face), `reconnect`,
  `multicast_glue` and `link_collision` under both; the link pipelines and their writer tasks.
- **The program.** `wz-ap-demo` composes the engine for a router, a peer and the demo's roles,
  with its own argument reader (`args.rs`), runner and session driver.

## 3. Where two layers hold one fact

"Copies" counts the places that hold the fact itself (a key's text, an id, a callback, a
verdict), not the places that read it; "per face" multiplies by the faces a session holds.

| fact | where it is held today | copies | owner in the target (section 5) |
|---|---|---:|---|
| a subscriber of the program: key, origin, links, callback | façade (`wz-capi-c` `SubscriberState`'s key; `wz-zenoh` `SessionInner::subscriptions`); registry `SubEntry` (key `String`, callback factory); per face `FaceEntry::subs` (a handle) and the face observer's row (key, a callback minted for that face), and with aggregation `AggregatedSubscriberTable`; on a node, the `Local` broker hat's declaration and `local_subscribers` for delivery | 2 + 2 per face; 3 on a node | one `SubscriberRow` of `SessionTables`, which is also the `Local` face's declaration |
| a queryable | as the subscriber (`QblEntry`, `FaceEntry::qbls`, the observer's queryable registry; `wz-zenoh` `queryables`; `local_queryables` on a node) | 2 + 2 per face | `QueryableRow` |
| a liveliness token | `TokenEntry`, `FaceEntry::tokens` (one `LivelinessToken` per face), the observer's local tokens; on a node the hat, `advertised_tokens` and the local face thread's own list; `wz-zenoh` `tokens` | 2 + 2 per face | `TokenRow`; what was advertised into each region stays the routing's, as upstream's propagated set |
| a liveliness subscriber | `LiveSubEntry`, `FaceEntry::live_subs`, the observer's row per face; on a node the local face thread's keys and counts | 2 + 2 per face | `LivelinessSubscriberRow`, the alive keys read from the routing's token table |
| a matching listener | `MatchEntry` and `MatchAggregate`; per face `FaceEntry::matches`, the `MatchingWatchList` of the face's remote tables and the session's `matching_interests` refcount; `wz-zenoh` `matching_listeners`; `wz-capi-c` `MatchTarget` | 3 + 3 per face | `MatchingRow`, owned by its write filter's row |
| a write filter and its interest | `FilterEntry` and `FilterCache`; per face `FaceEntry::filters` (a `MatchingInterestHold`); `face_epochs`, `mcast_epochs` | 2 + 1 per face | `WriteFilterRow`, its verdict kept against the routing's version |
| a declared key expression | the registry's `SessionTables::keyexprs` and each entity's `WireKey` and held handles; `wz-capi-c` `DeclaredKeyexpr`; on a node `wz-zenoh` `RouterKeys` | 2 tables | one `keyexprs` table, on every mode |
| ids | the registry's entity ids; `next_match_id`, `next_filter_id`, `next_group_id`, `next_face_watcher_id`, `last_decl_watch_id`; on a node `RouterEngine::ids` (`wz-zenoh`), `next_hosted_id` (the hat), `next_request` and the port engine's `next_entity_id` and `next_local_id` | 11 counters | `SessionTables` mints entity, key expression and request ids; a handle names the rest |
| a pending get | `wz-zenoh` `PendingQueries` and `QuerierEntry`; the registry's fan (`QueryTargets`, `QueryFace`) under the port's `TokenLink`; per face the observer's `Requesters` (request id, a consolidation of its own); on a node `local_face.rs` (`QueryHold`, `ReplyRegistry`) | 3 + 1 per face | one `PendingGetRow` with its legs and one consolidation |
| a query held past its handler, and its Final | `final_holds` per face; the session core's `HeldSlab` and the port's `lodge`; `wz-capi-c` `HeldRoute` and `PendingReply`; the router's `HeldRouterQuery` | 4 | one held-query row of the routing: the Final goes with the last holder |
| a face: its link, its peer's zid, its direction | the registry's `faces` (`FaceEntry`: the session, the peer zid, `dialled`) and its four sender views; the router's `Tables::faces` (`RouterFaceState`) and `joined_links`; the transport's own facts | 2 models, 5 views in one | the routing's one face table; L2 holds the transport; a sender's view is a version of the table |
| who listens to faces coming and going | the registry's `face_watchers`; the router's `FaceWatches` and `FaceEvents`; `wz-zenoh` `transport_listeners` and `link_listeners` | 2 + the façade's | one face event list of the routing |
| where the node listens | the registry's `listen_locators` and `group_locators`; `RouterState::listen_locators` | 2 | the driver's listeners, read by the routing for a Hello and the admin space |
| the session's policies, limits and defaults | `SessionState::session_defaults`; `RouterState`'s defaults, policy and limits; `TokioSession::policy` per face; `wz-zenoh` `policies` | 1 per model + 1 per face | the open's one resolved value, held by the session |
| the node clock | `TokioSession::node_hlc` (shared by every face), `wz-zenoh` `hlc` and `timestamps`, the node's engine | 3 | one clock of the session |
| a sample on its way to a callback | per face a `FireJob` in the `DeferredFireQueue`; on a node the `LocalFaceSink`'s queue and the local face thread; the per-thread delivery marks (`wz-capi-core/src/deliveries.rs`) | 1 owned copy of each sample | none: the row's callback is called where the bytes lie (P4, P11) |
| interceptors (access control, downsampling, low pass, QoS overwrite) | the egress and ingress chains of each `TokioSession`; the router's chains per face | 1 per face per model | a policy of the face in the routing, as upstream's interceptors are |

Three causes make every row above, and they are structural, not local:

1. **Two session models.** A client or a peer opens a face registry; a router, or a node with a
   south, opens the region-hat forwarder. Upstream has one: every mode is the dispatcher with
   its hats, and the API session is a face of it
   (`zenoh/src/net/routing/gateway.rs` @ `Region::Local,`; `docs/peer-region-hats.md` section
   12). Each façade carries both (`Engine::Tokio | Engine::Router`, the holders' `Registry | Node`
   arms), and each fact the node needs is built twice.
2. **A face is a whole session.** In the registry a face is a `TokioSession` with application
   tables of its own, so every declaration is held once in the registry and once per face, and
   the matching, the write filter, the pending get and the held query are computed per face and
   merged above it. The router already holds a face as transport only; the registry does not.
3. **Delivery through queues, and façades that keep state.** A callback is staged as an owned
   job and run from a queue (the deferred fires, the node's local face thread) because the
   tables are locked while a dispatch reads them; and each façade keeps lists, keys and counters
   of what it declared, because no layer under it holds them once.

## 4. Principles of the AP side

P1 to P12 of `docs/c-abi-architecture.md` hold as written. The AP side adds these, each against
a cause of section 3.

A1. **One session model for every mode.** A session is one dispatcher whose hats are chosen by
the node mode and the regions (client, peer, router, broker), and the program's session is its
`Local` face, as upstream's is. A client is the dispatcher with the client hat and one north
face, a peer with the peer hat; no face registry stands beside it. The node's open at node mode
Client or Peer, with no south, is that session (`docs/peer-region-hats.md`, sections 3 and 15).
Against cause 1: each fact a mode needs is built once, and no façade branches on the mode.

A2. **A face is its transport and what its peer told it.** L2 holds the face's transport (the
`SessionLinkActions` of today); the routing holds the face's record: its peer's zid, its region,
its aliases, what its peer declared and asked (`wz_session_core::peer_tables::PeerTables`). A face
holds no table of the program's, no callback, no clock and no copy of a policy. Against cause 2.

A3. **The program's entities are rows of one `SessionTables`, and the `Local` face's
declarations are those rows.** The table set is `docs/c-abi-l3-tables.md`'s (sections 3 and 4),
the same for every preset; the hat reads the rows for the `Local` region and keeps no hosted list
beside them. The AP presets take the heap profile (a row table grows to its bound) and the
routing's tables as published versions (`docs/router-table-snapshots.md`).

A4. **Three façades over one operation surface.** `wz-capi-pico`, `wz-capi-c` and `wz-zenoh`
call the session's operations directly (P5, P7): one concrete type, no trait object, no port. A C
closure is held by its row as its `(call, context, drop)` (`CClosure`), a Rust closure as a
shared `Fn` (`ArcCallback`), chosen once per build. The zenoh-c façade does not go through the
Rust façade (section 7). Against cause 3.

A5. **The data path takes no session-wide write lock.** A publish reads its route from the
published version of the routing tables and writes only the transmit state of the faces it
reaches, each under that face's own lock; a receive reads the bytes where they lie and calls the
rows' callbacks with no lock held (P4, P11). A writer (a declaration, an undeclaration, a face
that comes or goes) makes the next version. Against cause 3.

A6. **Drivers place faces and hold no rule** (E2). A face's loop is the unit, and a policy places
the loops on threads: one thread for every face, a thread per face (`docs/parallel-faces-design.md`:
a callback that blocks holds up its own link and no other) or a thread per core with the faces
partitioned among the cores (the router; P7 of `docs/c-abi-engine-and-memory.md`). The Rust
façade's futures complete from the rows' callbacks through wakers (driver C of E2). tokio is a
dependency of a link driver that needs it (QUIC) and a type the Rust surface names
(`zenoh::internal`), never the place of a protocol rule.

A7. **No allocation per message after open.** On every AP preset the data path (a put, a
delivery, a query, a reply, a fragment chain's reassembly) allocates nothing once warm. The
declaration plane of the Rust façade may grow a row in the heap profile, counted per operation
against upstream's. The C ABI presets keep E3 (nothing from the heap after open), the zenoh-c one
included once it runs on the engine.

A8. **Host services are programs of a session, not parts of the engine.** The storage manager,
the REST plugin, the admin space's queryables and plugins are entities of a session, as
upstream's plugins are on its runtime; the router program is a thin program over the one open,
as `zenohd` is over `zenoh`. Interceptors (access control, downsampling, low pass, QoS
overwrite) are a face's policy in the routing, where upstream's are.

A9. **One open.** A configuration document is resolved once into one plan (`OpenPlan` of
`wz-capi-core/src/open_plan.rs` today, beside the runtime's own reader in
`wz-open-plan/src/zenoh_config.rs`) that every preset's open consumes. Whether a key is
applied by the session (`SESSION_HONOURED_KEYS`) or by the engine is a column of the one table of
decision D6 of `docs/zenoh-api-on-the-engine.md`.

## 5. The target layers

```
  Rust program             C program (zenoh-c ABI)       C program (zenoh-pico ABI)
     │ zenoh::*               │ z_* / zc_* / ze_*            │ z_* / zp_* / zext_*
     ▼                        ▼                              ▼
  L4 wz-zenoh              wz-capi-c                      wz-capi-pico      handles, marshals, closures
     └──────────── the session's operations: one concrete surface, no port ────────────┘
  L3 session   SessionTables: keys, entities with their callbacks, gets, write filters, matching
     routing   faces (PeerTables), hats by region, route memos, held queries, face policies
  L2 transport per face: establishment, lease, sn, batching, fragmentation, reassembly
  L1 codec     views and lent encoders
  L0 drivers   face loops placed by policy, wait set, timers, link drivers, the async adapter
  services     storage manager, REST, admin space, plugins: entities of a session, above L4
```

| today | in the target |
|---|---|
| `wz-capi-c` | the façade alone: handle places, marshals, closures handed to rows; no holder that branches on a mode, no copy of a key |
| `wz-zenoh` | the façade alone: builders, handlers, futures over the rows' callbacks; no `Engine` enum, no lists for the close (the close walks the session's rows) |
| `wz-capi-port` | out of every optimised library build (section 5 step 5 of `docs/c-abi-architecture.md`); what of its vocabulary stays (`Refusal`, the ids) is the session core's |
| `wz-capi-core` | gone: the registry (`faces`) into L3, `drive` into L0, `open_plan` into the one open, `router_node` into nothing (a node is the session at its mode), `engine_port` with the port |
| `wz-runtime-tokio` `session/` | gone: its tables are L3's rows, its transport is L2, its deferred fires go (P11) |
| `wz-runtime-tokio` `router_forward` and the modules it computes through | L3's routing, with no runtime in it: its locks are the driver's, its versions the tables' |
| `wz-runtime-tokio` `accept_loop`, `session_open`, `session_glue`, `reconnect`, `multicast_glue`, `link_collision` | one sans-I/O face lifecycle in L2 answering effects (step 6b of `docs/c-abi-architecture.md`) and one loop per runtime in L0 |
| `wz-runtime-tokio` links and their pipelines | L0 link drivers |
| `wz-runtime-tokio` storage, plugins, authentication stores, the advanced publisher's host | `wz-storage`, `wz-admin`, a plugin crate, `wz-ext-pubsub` (whose rules are there already) |
| `wz-runtime-tokio` interceptors | the routing's face policies |
| `wz-runtime-tokio` `zenoh_config` | the one open |
| `wz-ap-demo` in its router mode | a router program over the one open; the demo's roles become example programs |

Against upstream, layer for layer:

| upstream | the wz target |
|---|---|
| zenoh-c `src/`, over `zenoh` | `wz-capi-c`, over the session's operations |
| `zenoh/src/api`: builders, handlers and the session's state | `wz-zenoh` (builders, handlers) and `SessionTables` (the state) |
| `zenoh/src/net/routing`: dispatcher, hats, interceptors | L3's routing |
| `zenoh/src/net/runtime`: the orchestrator's connect, scout and listen | L0's face loops and the open plan |
| `io/zenoh-transport` | L2, `wz-session-core` |
| `io/zenoh-link*` | L0's link drivers |
| `zenohd` and `plugins/` | the router program and the host services |

## 6. Migration

Each step lands on its own, keeps every suite green (Layer C1cc for zenoh-c's tests, Z8's tests
and examples, Layer Z for zenoh-pico's, the AP matrix's runs), names the reading it expects to
move and is judged by that reading. A row that moves is committed as the tighter row in the same
round (the matrix's ratchet); none is moved by hand.

- **S0. The readings first.** Its parts are independent of each other and of every later step.
  - **S0a. Bytes by area for the AP pairs.** The size ledger (`scripts/lib/size_ledger_gate.py`)
    reads `libwz_capi_c` against `libzenohc` built with zenoh-c's default features, `z_put` of
    the two Rust arms, and the router program against `zenohd`, by the areas: façade, session
    tables, routing, transport, links, drivers, key expressions, codec, configuration, host
    services, third-party runtime (tokio, rustls, quinn), language support. A ratio ratchet per
    area (P9). Expected: the excess in the façades and in the session model, the routing near
    1; section 1.2 is replaced by it.
  - **S0b. An allocation cell.** Allocations per operation after open (a put, a delivery, a get,
    a reply, a declaration) of both arms, counted by a preloaded counter as `heap_peak.so` reads
    the peak: a workload `alloc` of `scripts/host-bench/ap_matrix.py` with rows
    `allocs_per_op` (lower is better). The data path's rows target 0 and lock there.
  - **S0c. The zenoh-c pair.** zenoh-c's own `z_pub_thr`, `z_sub_thr`, `z_ping` and `z_pong`
    built against both libraries, as a third pair of the matrix with the `api` pair's cells.
  - **S0d. A profile of each losing family**, once: `api/thr/p2p/8`, `router/fanout/r1/16`,
    `router/scaling/r1/1` and `api/open/p2p`, CPU per message by crate and module, committed as
    a reading beside the matrix's run. Every later step names the share of it that it removes.
- **S1. One session model (A1).** The largest step, one capability at a time.
  - **S1a. The inventory.** What the registry does that the dispatcher does not, each a row with
    its test: write filters and their epochs, matching aggregates, declaration watches, groups,
    link restriction, the all-or-none publish, admission retry, declaration aggregation, the
    session's multicast faces, a client's reconnect and replay. Each is built into the
    dispatcher at the client and peer hats.
  - **S1b. The open.** The façades open a client and a peer on the dispatcher, behind a feature
    first, with C1cc and Z8 run on both arms.
  - **S1c. The arms.** The holders' `Registry` arm and `Engine::Tokio` go, kind by kind:
    subscribers, queryables, tokens, liveliness subscribers, matching, gets.
  - **S1d. The deletion.** `SharedSession`, `FaceEntry`, `CApiForwarder`, the per-face
    `Session<R, T, Unicast>` and the registry's drive go.

  Measured by: the façade and session-model areas (S0a) fall; no completeness row grows; no
  matrix row grows. Expected and not measured: `api/open` and the API pair's CPU per message
  fall as the per-face copies and the fan over the faces go.
- **S2. One table set (A3).** The `Local` face's declarations become `SessionTables` rows: the
  hat reads them for the `Local` region, and `local_subscribers`, `local_queryables`, the local
  face thread's state, `RouterKeys`, the façades' lists and the eleven counters of section 3 go.
  It shares the table set with step 4 of `docs/c-abi-architecture.md` and takes each kind after
  that step has landed it. Measured by: section 3 read again, every row one copy; the session
  tables' area.
- **S3. Delivery in place (A5, P4, P11).** A receive calls the rows' callbacks from the received
  bytes with the tables let go of; the `DeferredFireQueue`, the local face's queue and thread and
  the delivery marks go. Measured by: `cpu_ns_per_msg` of the `thr` and `fanout` rows, the
  delivery's `allocs_per_op` at 0, the heap peak.
- **S4. Thin façades (A4).** `wz-capi-c` and `wz-zenoh` call the session's operations, the port
  leaves the optimised library builds, the marshals lend views for the length of a call, and the C
  closures are row callbacks written once for both C ABIs (step 5 of
  `docs/c-abi-architecture.md`). Measured by: the façade area against zenoh-c's `src/` with its
  share of `zenoh/src/api`.
- **S5. The routing without a runtime (L3).** `router_forward` and the modules it computes
  through move under the session core, with the driver's lock and wake in place of
  `PlainMutex` and `Notify` and the egress queues as L2's per face. The cooperative engine's
  choice of the faces a publish goes to becomes the client and peer hats of the same
  dispatcher, so the pico and AP presets route by one code. Measured by: the routing area of the
  AP pairs; the pico ledger's sessions area not grown (the hats beyond client and peer stay
  behind their features).
- **S6. One face lifecycle (step 6b of `docs/c-abi-architecture.md`).** A face's dial, admission
  (`wz_session_core::link_admission`), open, lease end, close and redial are one sans-I/O value
  answering effects, and each runtime's loop carries them out; `accept_loop`, `session_open`,
  the drive of `session_glue`, `reconnect`, `multicast_glue`, `link_collision` and
  `wz-capi-core`'s `drive` fold into it. Measured by: the drivers' area; `open_us`.
- **S7. Drivers by policy (A6).** Every AP preset on the one engine: zenoh-c's on driver B with
  a thread per face, the Rust façade's futures over the same, the router a thread per core with
  its faces partitioned. Measured by: `router/scaling` 1 to 8, `router/fanout/r1/16`, the
  `thr` rows.
- **S8. Host services out of the engine (A8).** The storage manager, plugins, REST and the
  authentication stores move above the session (`wz-storage`, `wz-admin`, a plugin crate), the
  advanced publisher's and subscriber's host to `wz-ext-pubsub` over the session's operations,
  and the interceptors become face policies of the routing. Measured by: a dependency-direction
  gate that the engine names no host service, as the server layer's split has; the router's
  completeness rows.
- **S9. The router program.** A program over the one open, as `zenohd` is; the demo's roles
  leave it for example programs, and its argument reader becomes the configuration document's.
  Measured by: the router binary's areas (its size row is WIN and stays); the configuration-keys
  shortfall at 0.
- **S10. The tokio engine path goes** (P5 of `docs/c-abi-engine-and-memory.md`). Preconditions:
  S1 to S7, and every AP suite graded on the one engine. `engine-tokio`, `wz-capi-core`, the port
  in optimised library builds and the tokio-only features go in one change.

Order: S0 first. S1 needs nothing else on the AP side. S2 follows S1 and step 4 of the C ABI's
migration kind by kind; S3 follows S2. S4 follows S1 and goes with the C ABI's step 5. S5 follows
S1 (the dispatcher holds every mode); S6 goes with the C ABI's step 6b; S7 follows S5 and S6. S8
can land at any time; S9 follows S8. S10 is last.

The end state: every AP matrix row, the zenoh-c pair's included, locked at WIN; every area of the
AP pairs at or under upstream's same area, locked; the data path's `allocs_per_op` 0 and locked,
the declaration plane's at or under upstream's; every completeness shortfall 0.

## 7. Rejected alternatives

- **Keep the face registry and fold its rows into one application half** (section 7 of
  `docs/c-abi-l3-tables.md`, for the AP presets). It removes the per-face copies of the
  application tables and keeps both session models, the façades' two arms and the node's own
  local face; every fact a node needs is still built twice. This note takes S1 and S2 in its
  place for the AP presets; that section names it if the owner accepts this note.
- **The zenoh-c façade over the Rust façade**, upstream's shape (zenoh-c's `src/` names
  `zenoh::Session` and its builders). Each C call would make and resolve a Rust builder and keep
  a counted handle and a boxed closure per object, and a C closure would be wrapped as a Rust
  `Fn`. Over one operation surface the row holds the C closure as it is and a call is one call.
  The measure the wz façade must beat is upstream's zenoh-c with its share of the Rust API.
- **Derive upstream's `net/` over wz's transport.** Two copies of the session's tables, which
  decision C13a refuses, and upstream's costs (a counted face, locked tables) are what the matrix
  measures wz against, not a structure to take.
- **Diet each layer in place.** On the pico library a local fold removed 2 to 6 KB against a
  structural excess (section 6 of `docs/c-abi-architecture.md`); rows that lose by 3 to 36 times
  are not reached by local folds.
- **A second engine kept for the AP presets.** Two engines keep two copies of each rule and they
  drift (E1; the mutual-dial race held by two rules in `docs/capi-pico-on-coop-engine.md`).

## 8. Open

- **O1 (owner). The limits of the zenoh-c preset.** E3 makes a C ABI preset reserve its memory
  at open from finite limits. zenoh-c has no compile-time bounds of the kind decision Q3 takes
  from zenoh-pico, so the zenoh-c preset needs a stated default for each limit that sizes a
  pool, set so that upstream's tests and examples run; each value and its reason are the
  owner's to state.
- **O2 (owner). The declaration plane of the Rust façade.** A7 lets it grow a row, counted
  against upstream's per operation; the alternative is that it reserves at open as the C ABI
  presets do, with `Vec` and `String` still the types its surface hands out (E3).
- **O3. A blocking resolve inside a callback under a thread per face.** A `get().wait()` in a
  callback of the face that carries the reply. The rule and its test stay decision D4's of
  `docs/zenoh-api-on-the-engine.md`; a driver may meet it by stepping the face from the waiting
  call, as zenoh-pico's single-threaded arm reads inside its wait. Not decided here.
- **O4. What the router's fan-out to 16 subscribers loses** (35.8 times) is not read; S0d reads
  it before S7 is said to repay it.
- **O5. Where the routing's crate boundary lies** (inside `wz-session-core` or a crate of its own
  under it, with no runtime) is decided with S0a's area table, since an area follows the crate
  and module that hold a line.
