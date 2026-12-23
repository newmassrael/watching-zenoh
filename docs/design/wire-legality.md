# Wire legality per link

Status: in progress, 2026-12-22.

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
It lists every place in wz's send paths that decides a direction, and every row where wz departed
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
| DeclareToken naming an interest | C->R, C->P, P->R | dropped | `zenoh/src/net/routing/dispatcher/token.rs` @ `if interest_id.is_some() && self.state.region.bound().is_south() {` |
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
  (`zenoh/src/net/routing/hat/broker/mod.rs` @
  `// 1. The broker hat is never the north hat, thus there are no interests to re-propagate`).
- A router answers every Interest from its own tables and asks nobody
  (`zenoh/src/net/routing/hat/router/interests.rs` @ `fn route_interest(`).

## 4. Where wz decides a direction

The router role (`wz-router-core`'s `FaceRouter`, made for a coop session only with a `node`
config) follows section 3:

- `router_faces` (`crates/wz-router-core/src/router_forward.rs`): a peer asks its router faces,
  a client its north face, a router nobody.
- `InterestFlow::admits`: the receive-side rules of 2.1.
- `owes_future_final`.
- `router_forward/brokered_interest.rs`: a brokered Interest goes north only.

The session-direct engine (`wz-capi-coop` with no router role, which is every coop session
without a `node` config) owes every face every row of its tables, and the link decides what of it
is sent. Every Interest and every Final this session originates leaves by one send,
`SessionLinkActions::send_interest`, which asks `SessionLinkActions::carries_interest` first.
Section 6 says what it answers. The other places that read a direction decide something else:

| place | what it decides |
|---|---|
| `wz_session_core::extbound::sends_initial_interest_final` | which link is owed the initial interest's DeclareFinal (peer hat pairs only) |
| `wz_session_core::extbound::declaration_interest` and `DeclaredFace::of` | the interest id the push to a face names |
| `wz_session_core::wire_dialect::WireDialect::asks_each_new_link` | whether a link that comes up is asked again for the liveliness subscribers' tokens: a question of when, which the link still answers with `carries_interest` |
| `wz-capi-coop` `engine/replay.rs` `start_link_replay` | the peer-hat push id and the Final owed |
| `wz-capi-coop` `engine/direct.rs` (`peer_is_client`) | the declared-key form told to a client |
| `SessionLinkActions` (`to_router`, key wire form) | the key form a router is sent |

## 5. The rows wz departed from

Each row was told to every face before `carries_interest`, and each has a test in
`crates/wz-capi-coop/src/tests/wire_legality.rs` that was red then:

| row | outcome upstream | test |
|---|---|---|
| V1a: a peer's write-filter Interest and its Final, to a client south of it | abort | `a_peers_write_filter_asks_a_client_south_of_it_nothing` |
| V1b: a peer's liveliness-subscriber Interest and its Final, to a client south of it | abort | `a_peers_liveliness_subscriber_asks_a_client_south_of_it_nothing` |
| V1c: a peer's liveliness get, to a client south of it | abort | `a_peers_liveliness_get_asks_a_client_south_of_it_nothing` |
| V2: a peer's write-filter Interest, CurrentFuture for subscribers or queryables, to an eastwest peer | debug-abort | `under_never_a_peers_write_filter_asks_an_eastwest_peer_for_no_entities` |
| V3: a peer's Interest Final, to an eastwest peer | debug-abort | `under_never_a_peer_ends_and_asks_an_eastwest_peer_nothing_to_come` |
| V4: a router's Interest for what is declared later and its Final, to a router beside it | debug-abort | `a_router_asks_a_router_nothing_to_come_nor_ends_on_it` |
| V5: a router's liveliness get, to a router beside it | dropped; the get waited out its deadline | `a_routers_liveliness_get_asks_a_router_nothing_and_ends_at_once` |

V1, V4 and V5 hold under every value of every policy. V2 and V3 are what zenoh-pico's own peer sends, so a
session that stands in for zenoh-pico sends them too: they are gone from a session under zenoh's
values and stay in one under zenoh-pico's, the core's default. They can be seen from upstream's
side only by an upstream built with debug assertions, which no oracle is (section 7).

## 6. One predicate and two policies

The table's Interest rows are one function beside `DeclaredFace` in `wz-session-core`'s
`extbound`, `wire_legality`, whose verdicts are section 2's four. `carries_interest` reads it for
one link:

1. **A node south of this one is asked nothing and told no Final.** No policy changes it: there is
   nothing to gain, as a client pushes what it declares to its north face unasked. Which end is
   south is read off the two roles and the bound each end announced on its Open
   (`extbound::LinkEnds`), as section 1 places a remote: a peer that a client gateway holds in
   its south is told so, stands south of the gateway and asks it.
2. **A peer beside this one** is asked what the session's policies say. The two originals differ
   there in two ways, and each difference is one policy:
   - `peer-asks-peers-entities`: `never` (zenoh, zenoh-c) or `when-a-router` (zenoh-pico),
     for subscribers and queryables. The link carries the Interest under `when-a-router`; that a
     zenoh-pico peer's filter asks nobody while no router is linked is its declaration's rule
     (`wz_capi_port::InterestRule::WhileRouterPeer`), read before any link is.
   - `peer-ends-asks-on-peers`: `never` (zenoh, zenoh-c) or `always` (zenoh-pico), for the
     Final.
3. **An Interest for what is declared later is carried only where its Final is.** One whose end
   the peer cannot take would stand there for good. This is what `never` of the second policy
   means for the Interests themselves, and it is written in this one place.
4. **Anything else is carried where its receiver takes it.** One it would drop is not: nothing
   would answer it. A router so carries nothing to any peer, as upstream's router asks nobody.

An Interest or a Final that is not carried answers as one that was sent, so its row counts as told
and nothing retries it. A liveliness get waits for its answer, so it is told
(`SendWireError::NotCarried`): the face is then no leg of the get, neither issued nor refused,
and a get with no leg is over at once, as upstream's router ends a current Interest from its own
tables (`zenoh/src/net/routing/hat/router/interests.rs` @
`RouteInterestResult::ResolvedCurrentInterest`) and its dispatcher sends the Final at once
(`zenoh/src/net/routing/dispatcher/interests.rs` @
`if let RouteInterestResult::ResolvedCurrentInterest = route_interest_res {`).

`carries_interest` is written as that reading by pairs of roles, so a send reads no table: a
router carries nothing, a peer beside a peer what the two policies say, and any other pair all but
an Interest for what stands now that asks for more than tokens.
`a_link_carries_only_what_its_receiver_takes` holds it to the table for every pair of roles, every Interest and Final and every value of the two
policies. The table's unit test is `each_role_carries_the_interests_its_peer_takes`. The rows of
2.3 are not in the predicate: wz sends none of them against the table today.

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