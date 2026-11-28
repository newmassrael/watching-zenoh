# The AP presets: target architecture

Status: design note, 2026-11-28. Survey and design only: nothing in it was built or run for it.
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
`wz-session-core`).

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
| of which the session handle | `wz-zenoh` `api/session.rs` | 14,694 | `zenoh/src/api/session.rs` | 3,266 |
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
  (`api/session.rs`, named 94 times in that file), and its `SessionInner` keeps nine lists under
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
| a pending get | `wz-zenoh` `PendingQueries` and `QuerierEntry`; the registry's fan (`QueryTargets`, `QueryFace`) under the port's `CancellableFan`; per face the observer's `Requesters` (request id, a consolidation of its own); on a node `local_face.rs` (`QueryHold`, `ReplyRegistry`) | 3 + 1 per face | one `PendingGetRow` with its legs and one consolidation |
| a query held past its handler, and its Final | `final_holds` per face; the port's `HeldSlab` and `lodge`; `wz-capi-c` `HeldRoute` and `PendingReply`; the router's `HeldRouterQuery` | 4 | one held-query row of the routing: the Final goes with the last holder |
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
