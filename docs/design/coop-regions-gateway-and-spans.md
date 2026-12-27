# Upstream's regions test on the cooperative engine: the client gateway and the routing spans

Status: design, 2026-12-20.

Layer Z8 runs upstream's test of its regions against the family's `zenoh` on the cooperative
engine. Its row was `unmeasured` when this was written (`docs/z8-expected.tsv`), and the nightly
reading of 2026-12-19 has two kinds of failure in it. All 14 tests of scenario 1 end in their own 60 s
timeout or in the 180 s bound: 10 with `Elapsed` and 4 with no end. About 50 tests of scenarios
2 to 8 deliver every sample and then fail the count of registrations: `left: 0` against 1, 2 or
3. This note covers both. Section 1 is the client gateway, which stops scenario 1. Section 2 is
the span contract, which the counts read. Section 3 is the tests. Section 4 is what this note
does not decide.

Upstream paths are relative to the zenoh checkout at the pinned version
(`scripts/lib/upstream_citation_anchor_gate.py`, `upstream_root()`); `a @ b` cites the line of `a`
that holds `b`. wz paths, written `a:n`, cite origin/main at the commit this note lands on.

## 1. Scenario 1: the client gateway takes no link from its south

### What upstream does

Scenario 1 is one router, three clients that keep a south, and three peers in each client's
south (`zenoh/tests/regions/scenario1.rs` @ `// Scenario 1`). Each client dials the router, listens, scouts on
its own multicast group, and states
`gateway: {south: [{filters: [{modes: ["client", "peer"]}]}]}`
(`zenoh/tests/regions/scenario1.rs` @ `let _z9100 = ztimeout!(Node::new(Client, "11aa9100")`). The peers join that group.

- **Peers find the client.** A peer autoconnects to a client, and a client answers Scouts
  (`DEFAULT_CONFIG.json5` @ `autoconnect: { router: [], peer: ["router", "peer", "client"]`,
  `DEFAULT_CONFIG.json5` @ `listen: { router: true, peer: true, client: true },`).
- **The client listens.** It binds its listeners before it dials
  (`zenoh/src/net/runtime/orchestrator.rs` @ `async fn start_client(&self) -> ZResult<()> {`, whose
  first step is `self.bind_listeners(&listeners).await?;`).
- **It places each remote by its south filter.** A remote that matches a subregion goes south;
  any other goes north (`zenoh/src/net/runtime/region.rs` @ `fn compute_transient_region_of(`). On the auto preset, a client
  places routers and peers north (`zenoh/src/net/runtime/region.rs` @
  `(WhatAmI::Peer | WhatAmI::Client, WhatAmI::Router) | (WhatAmI::Client, WhatAmI::Peer) => {`).
- **It takes one north-bound transport.** It refuses a second one only
  (`zenoh/src/net/runtime/mod.rs` @
  `bail!("Client runtimes only accept one north-bound transport");`). Remotes in its south it takes, as many as come.

Each test loops puts until every peer has every other peer's sample. That needs the client to
carry a put from its south to the router, and from the router back to its south.

### What the cooperative engine does

The client is opened as a node, as the tokio engine opens it. The plan reads it as one that fits
a node (`crates/wz-capi-coop/src/open_plan.rs:347`; the tokio arm's is
`crates/wz-zenoh/src/api/session.rs:956`). Its router places remotes by the south partition
(`crates/wz-capi-coop/src/engine/router_role.rs:982`).

But the client's ports never take a connection. `FacesAdded::hold_ports_while_handshaking`
(`crates/wz-capi-coop/src/engine/faces_added.rs:518`) holds them for every session whose role
is `Client`, for the whole life of the session. That rule came with af313189ec
("fix(capi-coop): Hold a client's ports for its whole life as zenoh"). Its test is
`a_clients_port_is_bound_and_takes_no_connection`
(`crates/wz-capi-coop/src/tests/listen.rs:1240`).

The rule is upstream's for a client that is not a node. On the auto preset every remote of a
client is north, so after its dial it takes no other transport. It is wrong for a client that
keeps a south. So on this engine no peer ever reaches the gateway, the three peer groups stay
apart, and the put loop never ends. The first reading of the file on this engine on record (2026-12-13, the
row above) already stops in scenario 1. af313189ec (2026-12-06) is older than that reading.

The tokio engine's accept loop has no such hold. It asks the router to place each face and drops
one it refuses (`crates/wz-runtime-tokio/src/accept_loop.rs:4316`). The router's answer,
`refuses_face`, carries upstream's one-north rule for a client node
(`crates/wz-router-core/src/router_forward.rs:17169`). Its test is
`a_client_node_refuses_a_second_north_bound_remote`
(`crates/wz-router-core/src/router_forward/client_hat_tests.rs:264`). The cooperative router
role never calls it: `hold_in_router` registers every face that comes up
(`crates/wz-capi-coop/src/engine/router_role.rs:2225`, the `RouterInbound::register` at line
2252).

### Observed

A probe on a branch that is not to land (origin/main with the peer-side interest fix merged in)
modelled the topology in the simulated world. It has a router node R and two client gateways G1
and G2 that dial R and keep `modes: [client, peer]` south. Peer P1 dials G1, peer P2 dials G2,
and P2 subscribes.

- **Unchanged, red.** P1's open never completes: the world stops moving
  (`the session waited 100000 times on a world that never moved`). The backtrace points at the
  open of P1, which dials G1.
- **One change, green.** With the hold above read as `Client && node.is_none()`, P2 hears P1's
  put. G2 and R hold P2's subscriber. G1 holds none, as upstream's client hat holds none north
  of it.

Command, run through bx on pc6:
`cargo test -p wz-capi-coop --features router,south-bound a_put_crosses_two_client_gateways`.

### Where the fix goes

Both changes are in the cooperative engine's body. They wait for the engine's owner to clear
them (section 4).

1. **`FacesAdded::hold_ports_while_handshaking`**
   (`crates/wz-capi-coop/src/engine/faces_added.rs:518`): hold the ports of a client that states
   no node (`config.node.is_none()`), as today, and leave a client node's ports to the rule that
   holds any other node's. A build without `router` gives `NodeAsk` no value, so `node` is
   always `None` there. The check then folds away, and that build's code does not change.
2. **`hold_in_router`** (`crates/wz-capi-coop/src/engine/router_role.rs:2225`): before
   `RouterInbound::register`, ask `RouterInbound::refuses_face` about the face. A face it
   refuses is closed, with the router's words as the reason, and never registered, as the tokio
   loop drops it. With 1 alone, a client node would take and route a second north-bound remote,
   which upstream refuses.

   This also closes a gap older than this note: a remote that the region rules cannot place
   (`zenoh/src/net/runtime/region.rs` @ `Router regions cannot be subregions of non-router regions`) is routed on this engine today, by a router as much
   as by a client node.

## 2. The span contract

### What upstream's test counts

Each scenario installs a capture layer with `debug,zenoh::net::routing=trace`
(`zenoh/tests/regions/scenario1.rs` @ `.with_env_filter("debug,zenoh::net::routing=trace")`). It counts the events that sit under two spans
(`zenoh/tests/regions/main.rs` @ `pub mod predicates_ext {`, its `register_subscriber` and
`register_queryable`):

- `register_subscriber` or `register_queryable`, with `self` equal to `north` and `res` equal
  to the key, read as debug objects; and
- `demux`, with `zid` equal to the node's own zid.

Upstream opens `demux{zid, src}` round each message a face sends the node, at DEBUG only
(`zenoh/src/net/primitives/demux.rs` @ `tracing::debug_span!(`). `register_subscriber` and `register_queryable` are
the hat's instrumented functions, `#[tracing::instrument(level = "debug", ..., ret)]`
(`zenoh/src/net/routing/hat/peer/pubsub.rs` @ `fn register_subscriber(`, and
`zenoh/src/net/routing/hat/client/pubsub.rs` @ `fn register_subscriber(`,
`zenoh/src/net/routing/hat/broker/pubsub.rs` @ `fn register_subscriber(`). `ret` makes the one event per call.

So the count is: how many times the node's north hat registered a declaration of that key. In
scenario 1 each peer counts the two other peers of its group, and so on. A routing that takes the
same steps meets the count only if it opens the same spans round them and makes one event inside.

### Where the tokio engine opens them

There are two bodies, one per kind of node:

- **A node** (router, gateway, or a peer that accepts sessions): the router core.
  `routing_spans::demux` is opened round each message of a face
  (`crates/wz-router-core/src/router_forward.rs:17535`, 17727).
  `routing_spans::register_subscriber` and `register_queryable` are opened round the
  registration in the hat of the face's region (`router_forward.rs:9065`, 9252). They are
  defined in `crates/wz-router-core/src/router_forward/routing_spans.rs`. Without the router
  core's `tracing-spans` every function there is an `#[inline(always)]` empty, which costs 0
  bytes.
- **A session that is no node** (a peer that scouts, a client): `session_spans::registered`
  (`crates/wz-runtime-tokio/src/session_spans.rs:67`) opens `demux` and the register span with
  its own macros, and makes the one event. It runs as a declaration sink on the remote tables of
  the node's one half (`session_spans::open_on`, line 43). The node installs it once
  (`SharedHalf::open_routing_spans`, `crates/wz-runtime-tokio/src/observer.rs:78`, called at
  `crates/wz-capi-core/src/faces.rs:3764`). A standalone session installs it at
  `crates/wz-runtime-tokio/src/session/mod.rs:3538`. Its test is
  `the_faces_over_one_half_open_its_routing_spans_once`
  (`crates/wz-runtime-tokio/src/session/tests.rs:10567`).

The facade turns both on only through the tokio engine's dependency
(`crates/wz-zenoh/Cargo.toml:537`). The tokio engine's `tracing-spans` carries the router core's
(`crates/wz-runtime-tokio/Cargo.toml:84`). The cooperative arm builds without that engine, so
neither body is in it, and every count reads 0.

### The one place the cooperative engine opens them

**One body.** The spans and the event are written once, in the router core's `routing_spans`
(`crates/wz-router-core/src/routing_spans.rs`). The module moves out of the router forwarder to
the crate root, so a build of either engine without the router links it, and each of its public
functions has one signature with or without the feature. Beside the router's `demux` and register
spans it holds two session-level functions written from them: `registered_north` (the register
span in the north hat, then `Held::returned`) and `session_registered` (`demux` round
`registered_north`). Then:

- `session_spans` keeps only its sinks, which call `session_registered`. Its own `debug_span!`
  lines are deleted.
- The cooperative engine calls `demux` and `registered_north`. Nothing about a span is written
  in it.

**A node on the cooperative engine** runs the router core's router
(`crates/wz-capi-coop/src/engine/router_role.rs`). Its faces are read by that router, which opens
the node spans already. All this side needs is a cooperative `tracing-spans` feature that turns
on `wz-router-core/tracing-spans`, and the facade's cooperative arm turning that feature on. No
line of the engine changes for it.

**A session that is no node** gets its peers' declarations into the remote tables of
`App` (`crates/wz-capi-coop/src/engine/registry.rs:1603`), whose sinks are typed by
`CoopSinks` (`registry.rs:1548`). The one observer type there before this was the declaration
watch's `WatchObserver` (`crates/wz-capi-coop/src/engine/decl_watch.rs:1184`), installed by
`decl_watch::install` (`decl_watch.rs:1221`).

The one place is a span observer installed in the same lists, once per session, at the open, on a
session that states no node (`crates/wz-capi-coop/src/engine/routing_spans.rs`, `Spans`). It is
the declared observer of `CoopSinks` under the feature: the declaration watch's observer beside
two variants that hold nothing, one per plane, which call `registered_north` with the key the
table registered. Holding nothing, it takes the room of the watch's observer in a row of the list,
which the arena lays out for a boxed observer.

The observer holds no zid. The dispatch of a Declare (`Dispatch::dispatch_declare` in
`crates/wz-capi-coop/src/engine/direct.rs`) opens `demux` of the session's zid round it, and the
observer's span opens inside, as upstream's hat registers inside the `demux` of the message. The
registration is not opened at the dispatch: that call sees the wire key before the face's mapping
resolves it and before the table decides to register it. The observer sees both after the fact,
as the tokio sink does.

**A build without the feature.** The variant, its install, the dispatch's `demux` and the router
core's bodies are all gone, so `Declared` keeps its one type and every image keeps its size. The
feature is off in every C library build, the facade's cooperative arm being the one that turns it
on. Its size verdict should read 0 on nostd, pdef, api and ship.

## 3. Deterministic tests

Each of these lands in the commit that makes it green. "Red by" names the line whose loss turns
it red.

1. `tests::router_role::a_put_crosses_two_client_gateways_of_one_router`
   (`--features router,south-bound`): the probe above.
   - It asserts that P2 hears P1's put once, and that G2 and R hold P2's subscriber.
   - CONTROL: the same two peers dialling R directly.
   - Red by: the node check in `hold_ports_while_handshaking`.
2. `tests::listen::a_clients_port_is_bound_and_takes_no_connection` gains a third row: a client
   that states a node takes the connection, as a peer's port does.
   - Red by: the same check.
3. A client node refuses a second north-bound remote on this engine.
   - G dials router R1. A second router R2 dials G. G closes that link with the router's reason,
     and `faces_up` stays 1.
   - CONTROL: a peer that G's south filter places south is taken.
   - Red by: the `refuses_face` call in `hold_in_router`.
4. Span counts, under the feature: a client in the simulated world dials a peer that is no node
   and declares a subscriber and a queryable.
   - A capture subscriber reads exactly one event under
     `register_subscriber{self=north, res=k}` inside `demux{zid=<the peer>}`, and one under
     `register_queryable`; none in the client's.
   - The router core's own test reads `session_registered` the same way.
   - Red by: the install of the span observer, and the dispatch's `demux`. The facade's feature
     line is read by the lane's `regions`.

How the lane confirms it: Layer Z8's `regions`. Scenario 1 should then end its put loops, with
the counts still at 0 until section 2 lands. After section 2, the row moves from `unmeasured` to
what it measures, in the commit that makes it better.

## 4. Not decided here

- **Ownership.** Sections 1 and 2 change the cooperative engine's body (`faces_added.rs`,
  `router_role.rs`, `registry.rs`, `decl_watch.rs`). The core session's one-drive lane may hold
  those files. The code waits for the coordinator to name the owner.
- **Peer autoconnect over multicast.** The probe dials the gateways' endpoints. Upstream's peers
  find their gateway by scouting it. That the cooperative client node answers Scouts on its group
  (`scout-answer`, opened from the plan's `scouting.answers`) is read from the code, not observed
  in scenario 1. It is the next thing to read in the lane's log once item 1 lands.
