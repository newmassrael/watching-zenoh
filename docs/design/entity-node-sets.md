# Node sets, a destination's group fallback and the link report

Status: in progress, 2026-12-14.

F4 to F6 built; F1 to F3 (the known-node table and node sets) not built. Base: `docs/design/entity-link-sets.md`, whose slots, sets and
`RowLinks::admits` test this document extends and does not replace.

## 1. What is asked, in one sentence each

| # | Meaning | wz general mechanism | A caller's part | How superiority is measured |
|---|---|---|---|---|
| F1 | An entity is declared to, written to and reached by only the remote nodes its node set admits, named by zenoh id. | A **node set** beside the link set in the entity's row (`RowLinks`): `Any`, `Only(bits)` or `Except(bits)`, a bitset over the session's known-node table (F2) whose width is derived from that table's limit. Each face carries the index of its peer in that table, resolved once when the face learns its peer's id, so `RowLinks::admits(face)` stays one bit test. At the ABI a node set is a caller array of ids, a count and a mode (`zext_node_set_t`), so raising the limit moves no ABI. Policy `entity-node-restriction`, off in every upstream preset. | Turns a per-entity selection (chosen known peers, or "known peers only") into an id array and `ONLY`/`EXCEPT`. | Per send and per declaration replay: zid comparisons per face (target 0, one bit test) against a scan of the known list per route; bytes per entity row (target 9 at the default limit); a test that a node outside the set never sees the declaration, a sample or a query answer, for each of subscriber, queryable, publisher, querier and token. |
| F2 | The session knows a bounded table of nodes by id, which node sets name by index. | A known-node table of `MAX_KNOWN_NODES` rows (a limit, `WZ_LIMIT_MAX_KNOWN_NODES`, default 64), held in place: filled first from the config (`zext_config_set_known_nodes`, a caller array and a count) and then by each declaration whose node set names an id not yet in it. A row is never reused while the session stands. Naming one node past the limit refuses the call whole with `Z_ERR_OVERFLOW`, nothing declared and the table as it was. | Hands a configured peer id list over at create. | Bytes held per session (16 per row, no heap); the refusal past the limit fixed by a test, not a truncation. |
| F3 | One write goes to the remote nodes a set names, inside the reach its entity was declared with. | The same `zext_node_set_t` as a member of a put's and a publisher put's options: it narrows the entity's reach for that call and never widens it; no group is a node, so a write with a restricted node set reaches no group. A call's ids are compared with each face's peer id and never enter the table, so a call names any node and holds no row. The session's own subscribers stay governed by locality (upstream's `allowed_destination`). | Passes a per-call id list, and turns "own id in the list" into the locality of the call. | Comparisons per face per call (the call's count; the table is not walked); a test that the write reaches exactly the named faces and no group; a test that the call cannot widen a publisher's declared reach. |
| F4 | A get addressed to one node is asked of the group that node is a member of when no link to it is up, and only that node's answers are taken. | The reserved `fallback` member of `zext_get_options_t` takes `ZEXT_GET_FALLBACK_GROUP`: with no unicast face reaching the destination, the get is asked of each joined group whose member table holds the destination and that asks queries; a reply on that leg from any other member is dropped. Never widened to every link. | Maps a get to one peer that may go over multicast to the destination plus this fallback. | Callbacks from members other than the destination (target 0, where a group-broadcast get delivers one per answering member); datagrams sent (one per group holding the node, none to a group without it). |
| F5 | The caller is told, per link, what became of each send of one get or one put. | `zext_link_report_t`: a caller-owned array of `{slot, outcome, node}` entries, with the count written, the count of links past the array's capacity, and the outcome values of `zext_send_outcome_t`. A pointer to it is a member of the get's and the put's options. One entry per face or group asked, a group once. | Copies the entries it wants into a report shape of its own (errors only, a busy-link count). | Heap bytes (0); entries written per link asked; a test with one link refused and one taken reporting each. |
| F6 | A liveliness get is asked on the links of a set only. | A `links` member of `zext_liveliness_get_options_t`, read as `zext_get_options_t`'s; the engine's snapshot walk already takes a set (`Session::get_on_link_set`, used by the zenoh-c preset's door). | Passes the set a liveliness declaration names. | Interests sent per get (exactly the set's up links, against every up link); a test with two links and a set of one. |

## 2. Upstream correspondence

- Locality restricts a sample or a query to the session or to remote entities,
  never to chosen remote nodes:
  `zenoh/src/api/sample.rs` @ `pub enum Locality {`, and a get's
  `zenoh/src/api/builders/query.rs` @ `pub fn allowed_destination(self, destination: Locality) -> Self {`.
  F1 and F3 add the node dimension beside it; locality keeps the session's
  own delivery.
- Upstream restricts messages by remote node id session-wide, in its access
  control: a subject may name ids
  (`zenoh/src/net/routing/interceptor/authorization.rs` @ `let zids = config_subject`),
  and a rule names the message kinds it governs, declarations among them
  (`commons/zenoh-config/src/lib.rs` @ `pub enum AclMessage {`). The
  subject of a face is resolved when the face is made, as F1 resolves a face's
  index in the known-node table once. F1 is that restriction per entity,
  without a policy engine on the send path.
- A liveliness get is one Interest to every face
  (`zenoh/src/api/session.rs` @ `pub(crate) fn liveliness_query(`,
  `options: InterestOptions::KEYEXPRS + InterestOptions::TOKENS,`). F6
  narrows the faces; the Interest is upstream's.
- Upstream has no get addressed to one node and no per-link send report; F4
  and F5 are wz's, on top of the destination wz already has
  (`crates/wz-capi-pico/src/get_to_peer.rs`).

## 3. F1 and F2: node sets

### 3.1 Model

```text
known nodes (per session, F2):  [id_0, id_1, ..., id_k]   k < MAX_KNOWN_NODES
face:                           FaceLink { slot, node }    node = index + 1, 0 = unknown
entity row:                     RowLinks { links, nodes }
nodes:                          Any | Only(bits) | Except(bits)
bits:                           [u64; ceil(MAX_KNOWN_NODES / 64)]
admits(face) = links.allows(face.slot)
               && (face is a group's || nodes.allows(face.node))
```

- `Only(mask)` admits a face whose peer is a known node in the mask; an
  unknown node is refused.
- `Except(mask)` admits every face but those of the known nodes in the mask;
  an unknown node is admitted.
- A group's face has many peers and no one identity, so a node set does not
  judge it: the link set alone does, as it does today. A program that wants an
  entity kept off a group states a link set without the group's slot. A write
  or a get addressed to nodes (F3, the destination) reaches no group, as an
  addressed write does today.
- A face's node index is written when its peer's id is known (the face's
  facts), with the slot through the existing `set_face_link`; before that the
  face is unknown and an `Only` row is not told on it.

### 3.2 Why this shape

- **Alternative A, a list of ids per entity.** Unbounded per entity, or a
  fixed cap per row that every entity pays; every send compares 16-byte ids
  per face. Rejected: the table plus bitsets bounds the memory at 16 bytes per
  known node and one bit per known node per row, and the send path compares
  nothing.
- **Alternative A2, a fixed 64-bit mask.** Makes 64 a limit of the feature
  and of the ABI. Rejected: the width is derived from `MAX_KNOWN_NODES`, and
  the ABI names nodes by id, so a build with a larger table changes no
  struct.
- **Alternative B, one link slot per known node.** The 64 slots are taken
  (dial, 31 listeners, 32 groups), and a face would then be in two slots, its
  listener's and its node's; a set cannot say "every node but these" with a
  union of slots. Rejected.
- **Alternative C, a node set that also judges groups by their members.**
  A group's member list changes while the entity stands, and one datagram
  cannot leave a member out. Kept out: the link set decides a group.
- **Polarity.** `Except` is what lets "the chosen known nodes, and every
  node not known" be one value; `Only` is "known nodes only". Both are needed
  for a selection over a list of known peers.

### 3.3 Where it is read

Every path that already reads `RowLinks::admits`: the declaration told to a
face and its replay to a face that comes up, a sample delivered from a face,
a query from a face reaching a queryable (a node not admitted then gets the
query's final and no reply), a reply's way back. No path gains a test of its
own.

### 3.4 Build and policy

- Cargo feature `node-sets`, implying `link-sets`: the face's node byte and
  the row's mask exist only with it. A build without it refuses a stated node
  set by name (`StatementNotHonoured`), as one without `link-sets` refuses a
  link set.
- Policy `entity-node-restriction`, off in the upstream presets: a node set
  stated while it is off is refused, as `entity-link-restriction` refuses a
  link set.
- Limit `MAX_KNOWN_NODES` (Kconfig `WZ_LIMIT_MAX_KNOWN_NODES`, default 64):
  the table's rows and the bitset's width. A config list longer than it is
  refused at the config door, and a declaration whose set names one node past
  it is refused with `Z_ERR_OVERFLOW`; both leave the table as it was.
- A node set names 1 to any count of ids; an empty one with `ONLY` or
  `EXCEPT` is refused with `Z_EINVAL`, and an all-zero id likewise.

## 4. F4: a destination's group fallback

- `fallback = ZEXT_GET_FALLBACK_GROUP` (1) is read only with a destination;
  with none it is refused as an unread member. In the session core it is
  `QueryOptions::node_fallback` (`peer_target::NodeFallback::Groups`); an
  engine whose build joins no group refuses it by name (`TargetPeer`).
- The walk asks the unicast face of the destination, as it does now. Only when
  no face took a leg does it ask the groups: each joined group whose member
  table holds the destination's id and that asks queries. A group that does not
  hold it is not asked, so the get never becomes a broadcast to nodes that are
  not the destination.
- The fallback leg owes one Final, the destination's. The get's row is narrowed
  to that node (`SessionTables::admit_answers_only_of`) before the request is
  written; each Response and ResponseFinal of the group is judged by the member
  the datagram came from (the read's `MulticastSource`, the JOIN-given id), not
  by the responder a Response may state, as a link's peer is the one its
  handshake named. Another member's reply is dropped and its Final ends
  nothing. The leg ends at the destination's Final or the get's deadline.
- No face and no group: the get ends answered with no reply, as now.
- Tests: `a_get_narrowed_to_one_node_takes_that_members_replies_and_final_alone`
  (session core), `a_get_to_a_node_no_link_reaches_falls_back_to_its_group_and_takes_its_answer_alone`
  (cooperative engine, three members, the other member answering first),
  `a_fallback_to_the_groups_is_refused_where_the_build_joins_none`,
  `the_groups_fallback_is_read_only_with_a_destination` (pico door).
- `fallback = ZEXT_GET_FALLBACK_GROUP_EVERY_MEMBER` (2,
  `NodeFallback::GroupsEveryMember`) asks the same groups under the same
  rules and takes every member's answers: the leg owes one Final for each
  member the query's target counts, as a get to every node asked of the group
  does, and the row is not narrowed. A write that states it falls back as
  under `Groups`, whose datagram every member takes anyway. Tests:
  `a_get_to_a_node_that_falls_back_for_every_member_takes_each_members_answer`
  (cooperative engine, the other member answering late),
  `a_get_that_falls_back_says_whose_answers_it_takes` (its reach).

### 4.1 A write's group fallback

A put or a delete addressed to one node takes the same fallback, `fallback =
ZEXT_WRITE_FALLBACK_GROUP` (1) in the write's options past `targets`
(capability `publication-fallback`, off by default, on in the `host-peer-ext`
profiles). zenoh-pico sends a multicast session's write on its one group
(`vendor/zenoh-pico/src/transport/common/tx.c` @
`_z_transport_tx_send_n_msg(&zn->_tp._transport._multicast._common, z_msg, reliability, cong_ctrl, NULL);`);
wz chooses the group by the node it holds.

- One decision, under the take that decides the write
  (`EngineState::groups_reached`, `peer_target::fallback_leg`): a face up to the
  node on a link the write may use takes the write alone, whether or not it has
  room; otherwise the one lowest-placed group whose member table holds the node;
  otherwise nowhere, reported `ZEXT_SEND_NO_ROUTE` by the door.
- No duplicate: never a face and a group, never two groups. A full face is no
  reason to fall back, so a run of writes the node takes on its face is never
  split with a group behind it.
- Order: one path per write, decided with the face table and the member table
  read under one take, and one group's reliable sequence numbers carry the run.
  A change of path, a face going up or down, is an epoch boundary: writes on
  either side of it are each in order on their own path.
- The router role refuses the fallback by name (`TargetPeer`): its router
  sends the session's writes by its own routes, and a group beside them would
  hand the node a write twice.
- Tests: `a_write_that_falls_back_takes_its_face_else_the_lowest_group_holding_its_node`
  (session core),
  `a_publish_to_a_node_takes_its_face_else_one_group_and_reaches_it_once_in_order`
  (cooperative engine: a face up, then cut; a control with no fallback; the
  second group's member hears nothing),
  `a_writes_fallback_is_read_only_with_its_node_and_its_report_is_lent_for_the_call`
  (pico door).

## 5. F5: the link report

```text
zext_link_outcome_t { uint8_t slot; zext_send_outcome_t outcome; z_result_t result;
                      uint8_t reserved[5]; z_id_t node; }
zext_link_report_t  { size_t struct_size; [reserved_size]; zext_link_outcome_t *entries;
                      size_t capacity; size_t count; size_t past_capacity; }
```

- One entry per face or group a send was decided for, in the walk's order; a
  group is one entry with its slot and an all-zero node.
- `count` is the entries written; `past_capacity` the links that had no room
  in the array. Nothing is allocated.
- `group_entries` (appended past the report's base, so an older program
  notes a group once): `ZEXT_GROUP_ENTRIES_PER_MEMBER` notes a group once for
  each member its table holds as the send is decided, by the member's id. A
  get reads the members under the hold that writes its group leg
  (`ReportedLegs::note_group_of`); a write's take keeps an entry for each
  member, noted dropped, which the group's leg settles once it was sent
  (`keep_members`, `note_group`), as a face's entry is.
- `result` is the code the operation answers for a send that came to the
  entry's outcome: the engine names why a link refused a send
  (`LinkRefusal`), and the door maps outcome and cause to the code it answers
  the whole get or write with (`outcome_result`), a get's drop and a write's
  apart.
- `reason` (the byte at offset 3, `zext_send_reason_t`) says why a send came
  to its outcome where the engine judged it, and is `NONE` everywhere else:
  `ABORTED` for a face decided on a live link whose link ended within the call
  that sent it, or before: its reaching the peer is not known. A get's or a
  write's face whose link has its sends closed once the send returns
  (`GetSend::cut`, `LinkLeg::settle_on`), in a client's session as in a peer's,
  or whose plan's or leg's write found no link, is noted or settled cut off
  (`LinkOutcome::Aborted`), whose entry the door writes `NO_ROUTE` with this
  reason (`outcome_reason`). Two cases are this
  definition and not exceptions to it: a send the program's batch window holds
  unwritten, whose call wrote the batch before it into the link's end, will not
  leave by that link; and, where sends of the same face run on two threads, a
  send whose bytes the link was handed just before another send found its end
  is told so too, bytes a stream was handed not being bytes the peer read. A
  send whose link ends after its call returned, its batch left to a later
  write, stays sent. A send cut within its call leaves the program's answer of
  the get or the write as it is with the link up. `NO_PEER` is for a write's
  group whose table held no member as its take read it (`keep_members`).
- Read from the column of each face's outcome the get's send already keeps
  (`GetSend::told`), and the put's per-face fan-out result.
- A write's report (`link_report` past the fallback in the write's options,
  `publication-fallback`): the take that decides the write notes each face it
  goes to, by its place, as dropped; each face's leg settles its entry once its
  link made something of the send (sent, no route, refused); a group's leg
  notes its group. A face whose leg never reached its link stays dropped. A
  write dropped past its wait is `DROPPED` whether or not the session's queue
  tells its caller (`HeldDrop::tells`) and whether or not its expiry ends the
  link: the link leaves a drop its answer does not tell for the report to read
  (`SessionLinkActions::take_untold_drop`), a get's as a write's, and the
  answer itself stays as it is. Filled
  where each face's leg is sent apart or under the send lock (`wz_write_reports`);
  refused by name (`LinkReport`) in the forms whose one leg holds the session,
  beside the all-or-none form, a retry or a set of nodes, and of a node whose
  router holds its groups. A node's own put is noted for each face its router
  picks (`Session::owed_legs`).
  Tests: `a_publish_to_a_node_reports_its_face_else_its_one_group`,
  `the_nodes_own_puts_report_names_each_face_its_router_picked`,
  `a_waiting_writes_report_names_the_full_link_by_what_ended_the_wait`,
  `a_put_a_full_group_drops_is_named_dropped_in_its_report`,
  `a_dropped_gets_report_names_the_full_link_whether_or_not_its_drop_is_told`,
  `a_blocking_put_spent_behind_those_kept_is_named_dropped_in_its_report`.

## 6. F6: a liveliness get's link set

- `zext_liveliness_get_options_t` gains `links` at its end, and
  `reserved_size` after `struct_size` (V3a, since the struct then holds a
  `uint64_t`). On a 64-bit target nothing before `links` moves; on a 32-bit
  one the members after `struct_size` move by 4 bytes: a break, allowed while
  the ABI has no major version (`docs/design/zext-conventions.md` R0), recorded in a
  pending ABI record (break, approved by the owner's delegate).
- The door passes the set to `SessionApi::get_on_link_set`, which refuses a
  set where the session honours none.

## 7. Order of work

1. F6 (smallest, the engine is ready).
2. F4 and F5 (the get's walk and its report).
3. F2, F1 and F3 (the table, the row and face bytes, the doors).

Each step lands with named tests that turn red when its deciding line is
reverted, and a pending ABI record for each struct it grows.
