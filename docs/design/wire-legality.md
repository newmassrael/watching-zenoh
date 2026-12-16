# Wire legality: what a node may send the remote of each link

A wz peer told a zenoh-c client that dialled it an Interest. zenoh's client takes no Interest from
the node it dials, so the client aborted (`unreachable!`, every build). No test saw it:

1. The interop tests set one implementation against the same role of the other and diff what
   each produced. None put an upstream client south of a wz peer or router.
2. Between two wz nodes the receiving wz client takes the Interest without complaint, so no test
   of wz against wz could fail.
3. The rules upstream applies to what it receives were never written down as wz rules. They live
   in three places: the dispatcher's "(illegal)" refusals, the hats' `debug_assert!` and
   `unreachable!`, and the direction checks of each hat's propagation.

This note does three things. It writes those rules down as one table, read from upstream 1.10.2.
It lists every place in wz's send paths that decides a direction, and every row where wz departs
from the table, each with the test that holds it. It also designs a role-matrix interop test that
can see a departure. Upstream paths are relative to the zenoh checkout at the pinned version
(`upstream_root()` of `scripts/lib/upstream_citation_anchor_gate.py`). `a @ b` cites the line
of `a` that holds `b`.

## 1. Places and directions

A remote is placed by the two roles alone unless a south partition says otherwise
(`zenoh/src/net/runtime/region.rs`
@ `fn compute_auto_region(mode: WhatAmI, remote_mode: WhatAmI) -> ZResult<(Region, Bound)> {`).
wz reads the same rule in `wz_session_core::extbound::auto_region` and names the outcome
`DeclaredFace`. The hat that handles a face follows from its region
(`zenoh/src/net/routing/gateway.rs` @ `fn build(`): a client's north face goes to the client
hat, a node's south face toward a client goes to the broker hat, and peers and routers go to the
peer hat and the router hat.

| sender -> receiver | sender's direction | receiver's face region | receiver's hat |
|---|---|---|---|
| client -> router, client -> peer | north | south (client) | broker |
| peer -> router | north | south (peer) | peer (south) |
| peer -> client, router -> client | south | north | client |
| router -> peer | south | north, remote bound south | peer (north) |
| peer -> peer | eastwest | north | peer (north) |
| router -> router | eastwest | north | router |

## 2. The table

Each row names the message, the pair, and what the receiver does with it. The outcomes are:

- **legal**: the message is taken.
- **dropped**: refused with a log, no harm done.
- **debug-abort**: a `debug_assert!` fires in a build with debug assertions; a release build goes
  on in an inconsistent state.
- **abort**: `unreachable!` fires in every build.

`bug!` asserts in a debug build and logs in a release build
(`commons/zenoh-core/src/lib.rs` @ `macro_rules! bug {`).

The pairs are: C->R, C->P, P->R (north); P->C, R->C, R->P (south); P->P, R->R (eastwest).

### 2.1 Interest, current or future

| pairs | outcome | evidence |
|---|---|---|
| R->C, R->P, R->R | dropped | `zenoh/src/net/routing/dispatcher/interests.rs` @ `"Ignoring interest from non-peer north-bound face (illegal)"` |
| any pair, from a router | dropped | `zenoh/src/net/routing/dispatcher/interests.rs` @ `"Ignoring interest from router (unsupported)"` |
| any pair, mode Current with subscribers or queryables, or without tokens | dropped | `zenoh/src/net/routing/dispatcher/interests.rs` @ `"Current interests may only refer to tokens (illegal)"` |
| any pair, aggregate with tokens | aggregate removed | `zenoh/src/net/routing/dispatcher/interests.rs` @ `"Ignoring aggregate interest option for tokens (illegal)"` |
| any pair from a peer, aggregate | aggregate removed | `zenoh/src/net/routing/dispatcher/interests.rs` @ `"Ignoring aggregate interest option from peer (unsupported)"` |
| **P->C** | **abort** | `zenoh/src/net/routing/hat/client/interests.rs` @ `unreachable!("south-bound client hat")` (register, current subscribers, queryables, tokens) |
| **P->P, CurrentFuture with subscribers** | **debug-abort** | `zenoh/src/net/routing/hat/peer/interests.rs` @ `fn send_current_subscribers(`, which asserts `debug_assert!(ctx.src_face.region.bound().is_south());` |
| **P->P, CurrentFuture with queryables** | **debug-abort** | `zenoh/src/net/routing/hat/peer/interests.rs` @ `fn send_current_queryables(`, same assertion |
| P->P, tokens, current or future | legal | `zenoh/src/net/routing/hat/peer/interests.rs` @ `fn send_current_tokens(` admits a north-bound peer |
| C->R, C->P, P->R | legal | the broker hat and the peer hat's south region take them |

### 2.2 Interest Final

The dispatcher's Final path has no direction check (`zenoh/src/net/routing/dispatcher/interests.rs`
@ `pub(crate) fn interest_final(&self, msg: &Interest) {`). It hands the Final to the receiving
face's hat.

| pairs | outcome | evidence |
|---|---|---|
| **P->C, R->C** | **abort** | `zenoh/src/net/routing/hat/client/interests.rs` @ `unreachable!("south-bound client hat");` (`unregister_interest`) |
| **P->P, R->P** | **debug-abort** | `zenoh/src/net/routing/hat/peer/interests.rs` @ `fn unregister_interest(`, which asserts `debug_assert!(!self.region().bound().is_north());` |
| R->R | debug-abort | `zenoh/src/net/routing/hat/router/interests.rs` @ `fn unregister_interest(` |
| C->R, C->P, P->R | legal | |

### 2.3 Declarations

| message | pairs | outcome | evidence |
|---|---|---|---|
| DeclareFinal with no interest id | any | dropped | `zenoh/src/net/routing/dispatcher/face.rs` @ `DeclareBody::DeclareFinal(_) => {` |
| DeclareFinal | C->R, C->P, P->R | dropped | `zenoh/src/net/routing/dispatcher/interests.rs` @ `fn declare_final(` |
| DeclareFinal | R->R | debug-abort | `zenoh/src/net/routing/hat/router/interests.rs` @ `fn route_declare_final(` |
| DeclareFinal of interest 0 (initial) | R->P | debug-abort, then `bug!` | `zenoh/src/net/routing/hat/peer/interests.rs` @ `bug!("Unknown initial interest");` |
| DeclareFinal | P->C, R->C, P->P, R->P (id not 0) | legal | |
| DeclareToken naming an interest | C->R, C->P, P->R | dropped | `zenoh/src/net/routing/dispatcher/token.rs` @ `(illegal)` |
| any declaration or data with a node id other than 0 | every pair but R->R | debug-abort | `zenoh/src/net/routing/hat/peer/mod.rs` @ `fn remote_node_id_to_zid(`, and the client and broker hats' |
| DeclareKeyExpr, DeclareSubscriber, DeclareQueryable, DeclareToken, their Undeclares | any | legal | no direction check |

### 2.4 Data and OAM

| message | pairs | outcome |
|---|---|---|
| Push, Request with node id 0 | any | legal |
| Response, ResponseFinal | any | legal, no checks |
| OAM link state | P->P, R->R | handled by the peer hat and the router hat |
| OAM link state | to a client or a broker hat | ignored (`zenoh/src/net/routing/hat/client/mod.rs` @ `fn handle_oam(`) |

So the table has 15 message kinds (Interest Current, CurrentFuture and Future, Interest Final,
DeclareFinal, DeclareKeyExpr, DeclareSubscriber, DeclareQueryable, DeclareToken, four
Undeclares, Push, Request, Response, ResponseFinal, OAM) by 8 sender-receiver pairs, with two
qualifiers: the Interest's options, and the declaration's interest id and node id. That is 120
cells. Three abort in every build: an Interest from a peer to a client, and an Interest Final from
a peer or a router to a client. Six debug-abort by kind and pair (the peer-to-peer Interest for
current subscribers or queryables, the Interest Final to a north-bound peer or router hat from
P, R->P and R->R, and the two DeclareFinal rows), and so does every cell but router-to-router
whose message carries a node id other than 0. The dropped cells are the Interests of a router and
the Current ones for entities, the DeclareFinal and the interest-naming DeclareToken from a
south-bound face. The rest are legal.

## 3. What upstream sends, which the table permits

A node's own Interest goes only where the table makes it legal and useful:

- A peer asks the faces that are south-bound of it, which for a peer means a router north of it.
  It asks tokens alone, Current, of the north peers whose initial interest is not yet finalized
  (`zenoh/src/net/routing/hat/peer/interests.rs` @ `.filter(|f| f.remote_bound.is_south())`).
  It asks a new face again only on that rule
  (`zenoh/src/net/routing/hat/peer/interests.rs` @ `pub(super) fn repropagate_interests(`).
- A client asks its one north face.
- The broker hat never propagates an Interest
  (`zenoh/src/net/routing/hat/broker/mod.rs` @ `fn repropagate_interests(`).
- A router answers every Interest from its own tables and asks nobody
  (`zenoh/src/net/routing/hat/router/interests.rs` @ `fn route_interest(`).

## 4. Where wz decides a direction today

The router role (`wz-router-core`'s `FaceRouter`, made for a coop session only with a `node`
config) follows section 3:

- `router_faces` (`crates/wz-router-core/src/router_forward.rs`): a peer asks its router faces,
  a client its north face, a router nobody.
- `InterestFlow::admits`: the receive-side rules of 2.1.
- `owes_future_final`.
- `router_forward/brokered_interest.rs`: a brokered Interest goes north only.

The session-direct engine (`wz-capi-coop` with no router role, which is every coop session
without a `node` config) tells every face every row of its tables. The places that decide a
direction there are these:

| place | what it decides |
|---|---|
| `wz_session_core::extbound::sends_initial_interest_final` | which link is owed the initial interest's DeclareFinal (peer hat pairs only) |
| `wz_session_core::extbound::declaration_interest` and `DeclaredFace::of` | the interest id the push to a face names |
| `wz_session_core::wire_dialect::WireDialect::asks_each_new_link` | whether a new link is asked for the liveliness subscribers' tokens: always on the zenoh dialect, **whatever the remote's place** |
| `wz-capi-coop` `engine/replay.rs` `started_replay` and `replay/at_once.rs` `transfer` | read `asks_each_new_link` for the replay walk |
| `wz-capi-coop` `engine/replay.rs` `start_link_replay` | the peer-hat push id and the Final owed |
| `wz-capi-coop` `engine/direct.rs` (`peer_is_client`) | the declared-key form told to a client |
| `SessionLinkActions` (`to_router`, key wire form) | the key form a router is sent |
| `wz_session_core::session_tables::told` `tell_asks` | marks the asks of a link as told without sending them |

No place decides whether an Interest, an Interest Final or a liveliness get goes to a face at all.
`send_interest` (write filters), `engine/liveliness.rs` `ask` (liveliness subscribers), the
retraction's `send_interest_final` and the get's `send_interest_liveliness_get` are told to every
face the row's link set admits.

## 5. Where wz departs from the table

Each departure has a test in `crates/wz-capi-coop/src/tests/wire_legality.rs`, which is red on
the tip it was written on:

| row | outcome upstream | wz today | test |
|---|---|---|---|
| V1a: a peer's write-filter Interest and its Final, to a client south of it | abort | told | `a_peers_write_filter_asks_a_client_south_of_it_nothing` |
| V1b: a peer's liveliness-subscriber Interest and its Final, to a client south of it | abort | told | `a_peers_liveliness_subscriber_asks_a_client_south_of_it_nothing` |
| V1c: a peer's liveliness get, to a client south of it | abort | told | `a_peers_liveliness_get_asks_a_client_south_of_it_nothing` |
| V2: a peer's write-filter Interest, CurrentFuture for subscribers or queryables, to an eastwest peer | debug-abort | told | `a_peers_write_filter_asks_an_eastwest_peer_no_current_declarations` |
| V3: a peer's Interest Final, to an eastwest peer | debug-abort | told | `a_peer_ends_no_interest_on_an_eastwest_peer` |

V1 is the bug the client hit. V2 and V3 can be seen only by an upstream built with debug
assertions, which no oracle is (section 7).

## 6. One predicate

The table fits one function beside `DeclaredFace` in `wz-session-core`'s `extbound`:

```rust
pub enum WireVerdict { Legal, Dropped, DebugAbort, Abort }
pub fn wire_legality(local: WhatAmI, face: DeclaredFace, message: WireShape) -> WireVerdict;
```

`WireShape` names the message kind and the qualifiers of section 2: the Interest's mode and
options, and the declaration's interest id and node id. Two places consult it:

1. **What a face is owed.** The session tables' told and owed walk (`tell_faces`, `tell_asks`)
   marks a row as told, without sending it, on a face for which the row's message is not
   `Legal`. This is the same shape `tell_asks` already has for the pico dialect. A row a face is
   never owed is never retried, and its retraction is never owed either.
2. **The send itself.** `SessionLinkActions` refuses an Interest, an Interest Final or a
   DeclareFinal that the predicate judges illegal for its link, as a defence beneath the tables.
   A refusal there is a bug in the walk and is counted, not hidden.

`WireDialect::asks_each_new_link` then reads the remote's place instead of the local role. The
zenoh dialect asks a new link only when the predicate admits the Interest on it, which is
upstream's `repropagate_interests` rule.

The predicate's own unit test is the table: one case per cell of section 2. Its evidence column
becomes the anchor citations the gate holds, so a pin move that changes a rule reds the citation
before it reds a test.

What wz serves beyond upstream (a peer's write filter, which upstream's peer never asks a peer
for) goes where the table makes it legal: a router face, and the tokens-only Current form toward
a north peer.

## 7. A role-matrix interop test that can see it

Each wz role (client, peer, router) is set against each upstream role, in both positions:
wz dials upstream, and upstream dials wz. That is 3 x 3 x 2 = 18 cells, less the two
client-to-client cells that zenoh refuses to place. Each cell:

- declares on each side a subscriber, a queryable, a token, a liveliness subscriber with history,
  a write filter (wz) or matching listener (upstream), and a liveliness get;
- passes one put and one query each way;
- retracts everything;
- then judges the upstream process: its exit status (0, not 134), and no line of its log that
  says "(illegal)", "unsupported" or "Unknown".

The upstream side must be built with debug assertions, or the cells of rows V2 and V3 show
nothing. Neither oracle today is:

- The zenohd oracle (`scripts/build-zenohd.sh`, cached at
  `~/.cache/watching-zenoh/oracles/zenohd/<version>/products/`) builds with `--release`.
- The zenoh-c oracle (`scripts/install-zenoh-c.sh`, the `zenoh-c` fixture) installs upstream's
  release archive.

The design adds one zenohd variant in the same pattern as the unixpipe, vsock, shared-memory and
stats ones: `ZENOHD_DEBUG_ASSERTS=1` builds from source with
`CARGO_PROFILE_RELEASE_DEBUG_ASSERTIONS=true` into `target/zenohd-debug-asserts`. The variant
name is in the oracle key, so the default oracle keeps its identity. The same build provisions
upstream's core examples (`z_sub`, `z_pub`, `z_get`, `z_liveliness` and the like) with
`--mode client|peer`, which gives the matrix its client and peer roles from one source tree. The
zenoh-c cells keep the release archive, which still shows every abort row (V1).

The matrix is a Layer Z lane of its own, by name, run by `scripts/verify-once.sh` like the other
interop lanes. Its expected count is 16 cells.
