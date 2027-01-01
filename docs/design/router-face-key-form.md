# The router core's key form for each face

Status: reference, 2026-12-15.

Where the router core keeps a face's key form, how a peer's id of a key the router holds no
declaration of resolves, and what the tokio node's refusal becomes (the row "router-core face key
form" of the R8 table of `docs/design/router-on-coop-engine.md`). It is a wz extension: upstream has
no dictionary of key ids, so no preset's parity moves. Steps K1 and K2 (section 8) are built
(`crates/wz-router-core/src/router_forward/face_key_form.rs`); section 1 is the refusal K2 lifted.
Every line number is of the tree `66d4b54c39` the design was read at.

## 1. What is refused now, and why

A node of either engine refuses a `key-wire-form` other than `declared` and a dictionary of key
ids every node shares (`zext/key-ids`):

- tokio: `crates/wz-capi-core/src/drive/router_node.rs:474-489` (the form at 475, the key ids at
  478-485).
- cooperative: `crates/wz-capi-coop/src/engine.rs:11660-11665` (`OpenError::NodeKeyIds`, its
  variant at 1538-1545, `CoopConfig::node` at 737-744), and the plan's refusal
  `crates/wz-capi-coop/src/open_plan.rs:367-370` (`PlanNotOpened::NotOnNode`). The test is
  `a_node_handed_shared_key_ids_or_another_key_form_is_refused`
  (`crates/wz-capi-coop/src/tests/router_role.rs:2847`).

The reason is one: on a node every face is read and written by the router core, and the router
core resolves a key only in the spaces its faces declared and names every key as a literal. The
dictionary and the per-link forms live in each link's session
(`wz_session_core::shared_key_ids::LinkKeys`, `shared_key_ids.rs:1192`, installed by
`SessionLinkActions::install_link_keys`, `session_actions.rs:15434`), which the router does not
read.

## 2. How a face's key goes on the wire now

The router keeps every key as text in its tables. Per face it keeps one alias table, the peer's
`DeclareKeyExpr`s (`RouterFaceState::keyexpr_table`,
`crates/wz-router-core/src/router_forward.rs:2156`, made empty at `register`, 15398; filled by
`absorb_keyexpr_declaration`, 7946-7956, which also drops the face's alias route memo). Lines
below without a file are of `router_forward.rs`.

Inbound, each kind resolves against that table alone, in the peer's space
(`MappingSpaces::peer_only`, `wireexpr_resolve.rs:742`: an `M=0` id refuses):

| kind | site |
|---|---|
| Push | `resolve_inbound_keyexpr` 10097 -> `lent_keyexpr` 2335-2356 (`peer_only` at 2344, 2352) |
| declarations | `resolve_declared` 7965, `resolve_sourced` 8085 |
| Interest | `respond_to_interest` 8831 (resolve at 8882) |
| Request | `route_request_held` 13591 (resolve at 13622; an unresolved key is answered by a Final at 13640) |
| Response | `forward_response` 14352 (resolve at 14383) |
| ingress judgement | `admit_inbound_facts` 6688 (6721), `full_keyexpr` 16684 |

Outbound, every key is a literal (id 0, the text):

| kind | site |
|---|---|
| declarations | `build_declare_subscriber(id, 0, Some(ke))` / `build_declare_token` / queryables in `register_subscriber` 8284, `register_token` 8668, `push_future_subscription` 10731, `push_subscriber_to_asking` 11259, the re-advertisements 10674 and 11904 |
| replay to a new face | `replay_declarations_to_new_face` 14760 (14812, 14897) |
| Interest answers | `dump_interest_subs` 9249, `dump_interest_qabls` 9355, `dump_interest_tokens` 9446 |
| own Interest | `send_own_interest` 9163 (`Some((0, Some(keyexpr)))` at 9173, 9180) |
| undeclarations | id only (`build_undeclare_subscriber`, `declare_build.rs:660`), or a literal `ext_keyexpr` |
| Request | `forward_request_to_face` 14303 (`set_request_keyexpr_literal` at 14325; also 14000, 14153, 14206) |
| Response | `forward_response` (`relay_response` with the literal at 14395) |
| ResponseFinal | no key (`forward_response_final` 14443) |
| Push | a received Put is kept as received only when it is a literal (`RelayPush::of`, `encoded_push.rs:163`); a held route sends only a `LiteralPush` (`router_forward/held_route.rs:15-20`); a fan-out encodes the carrier once for every face (`SharedCarrier`, held_route.rs:146) and sends `encoded.spliced()` (`egress.rs:784`, 827) |
| multicast groups | `broadcast_to_mcast_groups` 9880 (`Rewrite::LITERAL` at 9891) |

Every message to a face passes one funnel, `egress_through` (7568): the egress interceptors judge
it (7601), the QoS overwrite and the routing record follow, then the credit stage (7636), the
owed publish, or `send_to_face_actions`. The fan-out's shared bytes pass `egress_shared` (7468)
and `egress_held_shared` (7405) instead, which only a face with no egress interceptor takes.

The encoding is already split for a per-face key form: `EncodedPush::head_for` and
`spliced_under` (`encoded_push.rs:754`, 762), which no router path calls yet
(`docs/router-fanout-cost.md:121`, row 6).

## 3. Where a face's form is held

**The source** is the link's `LinkKeys`, which the engine installs before the link carries
anything: the cooperative engine at `crates/wz-capi-coop/src/engine.rs:8680-8686` (the form of the
endpoint the link was dialled to or taken on), the tokio engine at
`crates/wz-capi-core/src/faces.rs:4326` (`KeyIdPlan`, 3314). The router does not get a second
copy from the engine's open; it reads the link's.

**The holder** is `FaceRuntime` (`router_forward/face_runtime.rs:24`), made once at `register`
(`router_forward.rs:15389`) and shared by the face's `RouterFaceState` and by every `HeldFace` a
route keeps (`held_route.rs:34`). It is the place for what is fixed while the face is up, which
the form is: a second install replaces it only before the link carries anything. The send paths
already hold the runtime (`SendFace`, face_runtime.rs:83), so the form is read with no lock and
no hash per message. A field of `RouterFaceState` would not reach the held routes; asking the
link's session per send (`key_wire_on_link`, `session_actions.rs:15455`) takes the link's hold
for every face of every fan-out.

```rust
#[cfg(all(feature = "router", feature = "shared-key-ids"))]
pub(super) struct FaceKeyForm {
    /// The dictionary, when the link holds one: read inbound whatever the form.
    ids: Option<SharedKeyIds>,
    /// The link's form is `shared` and the peer did not announce itself a router.
    names_by_ids: bool,
}
```

`declared` and `literal` are one outbound form for the router: it declares no key expression, so
what it sends under `declared` is the literal. A router peer under `shared` is sent that form
(the module rule, `shared_key_ids.rs:32-33`), which is why `names_by_ids` folds the peer's role
(`FaceIo::peer_whatami_wire`) in at `register`.

**Which of the peer's ids are read in it** moves while the face is up, for a peer that announced no
dictionary: it is read on its link's having lost nothing, and a number it used or a key it declared
shows what it is. That judgement is the link's alone (`LinkKeys`). The router tells the link what the
peer named and declared (`FaceIo::hear_number`, `FaceIo::hear_key_declared`), which the records of a
router face reach no session to do, and takes the link's answer and the loss its receive tells of
(`IterationEvent::KeyTable`) into one byte of the face, which every key is read by with no lock. Links joined to one face are read side
by side: a number or a loss moves the byte only while the peer has shown nothing, and a declaration against
the dictionary always. One case is the router's own: over a link that may lose a declaration it reads no
number of a peer no one vouches for, where a session reads those of what the peer declares.

**The read** is one new `FaceIo` method under `wz-router-core`'s `shared-key-ids`,
`fn link_keys(&self) -> Option<LinkKeys>`: a copy of the link's `LinkKeys`
(`SessionLinkActions::link_keys`), `None` while the face holds no link. `SessionFace`
(`session_face.rs:55`) and the cooperative engine's `CoopFace` (`engine/router_role.rs`, under
the cfg `wz_router_shared_key_ids` its `build.rs` reads from the router core's statement, as
for the other items of a face) answer it. `FaceKeyForm::of` keeps what it needs of the copy:
the dictionary in K1, the form and the peer's role as well in K2.

## 4. Inbound: how a peer's dictionary id resolves

Each site of the inbound table above resolves in `MappingSpaces::peer_only(&s.keyexpr_table)
.with_shared(ids)` (`wireexpr_resolve.rs:640`) when the face's runtime holds a dictionary, through
one helper `RouterFaceState::key_spaces()`; the plain `resolve_wireexpr(body, table)` calls become
`resolve_wireexpr_in` (819). The order is the session's: the peer's own declaration of an id is
read first and the dictionary only for an id the named space does not hold, so a peer that
declares as upstream does is read as before. An `M=0` id (a reply that mirrors a request the
router sent by an id, section 5) has no own space here and falls to the dictionary
(`wireexpr_resolve.rs:857-859`).

An id with no declaration and no dictionary entry, or any id on a face whose link holds no
dictionary, resolves to nothing, as today: a Push is dropped, a Request is answered by its Final,
a declaration is not absorbed. Holding the same dictionary on every node is the deployment's
explicit choice (`shared_key_ids.rs:10-16`); the router adds no fallback.

The alias route memo (`alias_routes`, keyed by `peer_key(id)` at 10115) is sound for a dictionary
id: its text is fixed for the deployment, and a peer's later `DeclareKeyExpr` of the same id,
which then reads first, already drops the memo (7955).

Only a node a peer does not see as a router receives dictionary ids (a router peer is sent the
declared form), so this matters to a node of role peer and to a client's routing node.

## 5. Outbound: what changes per kind

The tables keep text; only the last step toward a face names the key. One function,
`FaceKeyForm::name(&self, msg: &mut NetworkMessage)`, rewrites a literal key to
`KeyIds::shared_wire` (`shared_key_ids.rs:468`) when `names_by_ids` holds, and leaves the message
alone otherwise. A build without the feature has the same function as an `#[inline(always)]`
no-op, as `named_by_shared_key` is in session-core.

- **Messages** (declarations, the replay, Interest answers, own Interests, Requests, Pushes sent
  as a message of the face's own): named in `egress_through` after the interceptors' verdict and
  the QoS overwrite and before the credit stage, so the egress rules judge the router's text, a
  held message is held in the face's form, and nothing is named twice. The replay runs after
  `register` made the runtime, so a new face's first declaration already carries its form.
- **Responses** are not named there: a reply names its key by the dictionary only as the mirror
  of its query, below, and whole otherwise, as a session's reply does
  (`shared_key_ids.rs` module rules).
- **Undeclarations** keep the id-only or literal `ext_keyexpr`: rare, and a literal is read by
  every receiver.
- **Requests and the reply mirror**: the querier's form is a fact of the query, so it goes on
  the query's row (`linkstate_pending.rs`, `PendingQueries::keep_asked`) beside the rid and QoS it
  already keeps, and out through `PendingQueries::asked` to `forward_response`. When the inbound
  face `names_by_ids` and the Request came by a dictionary id, the row keeps `(id, suffix, M)`; the relayed Response names its key by
  `shared_key_ids::reply_key` (565). The entry ends with the query, at the Final, a face's departure
  or the timeout sweep, so no second table and no second lifetime. The link session's own noted
  requests (`LinkKeys::note_request`) are not used for a router face.
- **Push fan-out**: `SharedCarrier` gains a second lazily made head, `encoded.head_for(..)` of the
  dictionary form; the key and the dictionary are the node's, so one head serves every face that
  `names_by_ids`. `credited_send_shared` and `unheld_send_shared` send `spliced_under(&head)` to
  such a face and `spliced()` to the others: no per-face encode, no copy. A face sent a message of
  its own goes through `egress_through` and is named there. The head is kept with the dictionary
  it was made for; a face of another dictionary is sent a message of its own.
- **Multicast groups and the node's own face**: unchanged. A group's peers are source-only faces
  with no per-peer form in the router (the group is T4's); the local face carries no wire.

## 6. Feature boundary and the pico image

- `wz-router-core` gains `shared-key-ids = ["wz-session-core?/shared-key-ids"]`. Every new item
  is under `#[cfg(all(feature = "router", feature = "shared-key-ids"))]`, the `FaceIo` method
  included.
- `wz-capi-coop`'s `shared-key-ids` (`Cargo.toml:931-935`) adds `"wz-router-core?/shared-key-ids"`,
  as `resource-snapshot` does (952).
- `wz-capi-pico` turns on `wz-router-core` only for `gossip` (`Cargo.toml:1257`), never `router`,
  and `router_forward` is `router`'s alone (`wz-router-core/src/lib.rs:122-124`). A pico build
  with `shared-key-ids` reaches the new feature through `wz-capi-coop?` and compiles none of its
  code, so its image does not move. Judged by the pico image measurement at or below the merge
  base and an equal `nm` symbol list of the pico library.
- The new feature needs a leg or an exemption in `scripts/lib/nondefault_feature_legs_gate.py` and
  a row where the feature census gates ask for one.

## 7. The tokio node's refusal

`wz-capi-core`'s `shared-key-ids` (`Cargo.toml:792-797`) does not turn on the router's, so the tokio
node's router is built without it and its refusal stays true. It stays, its comment saying the
cooperative node takes the form, and goes with the engine
(`docs/design/tokio-engine-exit.md`). Carrying it to tokio would cost one manifest line and its
own tests for an engine being retired.

## 8. Steps

| step | what | refusal after it |
|---|---|---|
| K1 | `FaceKeyForm` on `FaceRuntime`, `FaceIo::link_keys`, the inbound sites of section 4, the feature wiring | a node opens with a dictionary under `declared` or `literal`, and under `literal` (already what the router sends); `shared` still refused (`NodeKeyIds` and `NotOnNode` narrowed to it) |
| K2 | the naming of section 5: `egress_through`, the shared carrier's head, the fan's request key | none: `NodeKeyIds` and the plan's key-form refusal go |

## 9. Tests, with controls

Each in `wz-router-core` (router_forward tests) unless named; each names the line that turns it red.

| test | asserts | control | red when |
|---|---|---|---|
| a face with no dictionary keeps reading only its declarations | a dictionary id on a face whose link holds none is dropped | the same id declared by `DeclareKeyExpr` routes | `spaces()` adds a dictionary the runtime does not hold |
| a peer's dictionary id is read on each kind | Push, declaration, Interest, Request, Response by a dictionary id route as the literal does | the same messages as literals, same deliveries | any site of section 4 left on `peer_only` |
| a peer's declaration of an id reads before the dictionary | an id both declared and in the dictionary names the declared key; the memo is dropped by the later declaration | an undeclared id names the dictionary's | the `with_shared` order, or 7955 |
| each face is written in its own form | one fan-out to three faces (shared, literal, a router peer under shared): the first gets the id with `M=1`, the others the literal, same payload bytes | all three faces declared: byte-identical to today | `names_by_ids` ignoring the role, or the carrier sending one head to all |
| the egress rules judge the text | a deny rule on the key drops it for a shared face | the same rule on a literal face | naming moved before `admit_outbound` |
| a reply mirrors a query that came by an id | the relayed Response carries the request's id with `M` flipped; a reply on another key is literal | a literal query: literal reply | the fan not keeping the key, or `reply_key` skipped |
| a new face's replay is in its form | the first declarations to a shared face carry ids | a declared face's replay unchanged | the form set after the replay |
| the link session does not name a router message again | a Response the router sends through `SessionFace` leaves as the router named it | a session's own reply still mirrors | the session's send path rewriting a router message |

In `wz-capi-coop`: `a_node_handed_shared_key_ids_or_another_key_form_is_refused` becomes, at K1,
the refusal of `shared` alone with `literal` and a dictionary under `declared` opening, and at
K2 a node under each form that opens; two nodes and a peer under `shared` exchange a put, a get
and a token end to end, with the same three under `declared` as the control. A build of
`wz-capi-coop` with `router` and without `shared-key-ids` still compiles, with no key-form option.

## 10. Left open

- Settled: the cooperative engine makes every face's link in one place
  (`TransportState::place_wire`), which installs the link's `LinkKeys` before the handshake, so
  before the router's `register`: a face the node dialled from its config, one it took, and one
  attached after its open (`CoopEngine::attach_face`, the path its scouting and its gossip dial a
  found node on) each read a peer's ids (`tests::router_role::node_shared_key_ids::`).
- Settled: a group (multicast) face keeps no form, as no member names a key on a group by the
  dictionary. A session's link takes its `LinkKeys` when it is made
  (`LinkMaking::tell_made`, `crates/wz-capi-coop/src/engine.rs:9906`, installed at 9958 and
  9968), and a group is no such link: every key a session sends on a group goes through
  `GroupDeclarations::names` (`crates/wz-capi-port/src/group.rs:167-174`), the session's own
  declaration where the group is told its key expressions and the literal otherwise. That is the
  put (`GroupTx::publish`, `crates/wz-capi-coop/src/engine/group.rs:2520`, the key at 2565-2567),
  the query (`ask`, 2021, the key at 2053), and the announcements and retractions of entities and
  filters (4481, 4506, 4536, 4595); no module of the group in `wz-session-core` or
  `wz-capi-coop` reads `shared_key_ids`. What the router's group face reads is the literal or a
  member's own alias, which the record hands it as the literal (`InPlaceRecord::to_message`,
  `crates/wz-session-core/src/driver_loop.rs:1509-1512`, under `multicast-declarations`, which
  `router` turns on). `tests::router_group::key_ids::a_members_put_under_shared_reaches_a_client_through_a_node_without_the_dictionary`
  holds it: a member under `shared` with the dictionary puts on a key the dictionary names by an
  id, and a client hears it through a node that holds no dictionary.
- The alias of a dictionary id the router could declare to a declared-form peer (upstream's
  `DeclareKeyExpr` per face) is not proposed: the router sends no `DeclareKeyExpr` today, and
  that is a separate cost question (row 6 of `docs/router-fanout-cost.md`).
