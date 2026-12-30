# Entity link sets and a write filter per link

Status: in progress, 2026-12-16.

Part A on unicast links (4.1 to 4.3) is built on the cooperative
engine, behind its `link-sets`, and so are the group slots of that engine (3), the pico doors of
4.4 but the configuration rows, and part B on that engine (`write-filter-scope`). The order of
the work is section 7.

## 1. What is asked

A deployment that splits an application's traffic over its links statically decides at design
time, for each signal, which links carry it: which unicast links and which multicast groups. Every
engine of wz has to carry that out. zenoh-pico has no such statement; it is an extension of wz,
behind a policy that is off in a build made as upstream is.

Two parts:

- **A. An entity's set of links on the cooperative engine.** A publisher sends on the links of
  its set only. A subscriber, a queryable, a liveliness token and a liveliness subscriber are
  declared to the nodes behind those links only, and hear and answer nothing that arrives over
  the others. A query goes out on those links only. The set is stated when the entity is
  declared: by a `zext` door of the pico ABI, and by the configuration document.
- **B. A write filter that decides per link.** A put goes to a link or a group only when a peer
  behind THAT link or group declared a match. A deployment whose peers declare nothing (keys
  bound by fixed ids, no declarations on the wire) turns the filter off.

## 2. What existed before part A

- `wz_session_core::link_restriction` (`crates/wz-session-core/src/link_restriction.rs`) is the
  value every engine shares: `LinkSlot` (a number below `LINK_SLOTS`, 64),
  `LinkRestriction::{Any, Only(mask)}`, `FaceLink` (the slot a message arrived on) and
  `RowLinks` (a row's set, checked on receive). The policy `entity-link-restriction`
  (`deploy/wz-config.toml`) refuses a stated set while it is off.
- The tokio engine (`crates/wz-capi-core/src/faces.rs`) honours a set on the put, the
  declarations, the replay to a face that comes up later and the query. It numbered a face by how
  it came to be (`link_slot_of_face`): the dialling role slot 0, listener n slot n+1, the faces a
  listener accepts its slot, and a multicast group no slot. Its C ABI has the doors
  (`wz_capi_c_*_ext`, `crates/wz-capi-c/src/switch_doors.rs`, a `link_mask` per entity).
- The cooperative engine refused every stated set by name and numbered its faces by one counter;
  part A (4) replaced both.
- The write filter was one verdict per publisher or querier for the whole session in both engines:
  it opens when any peer of any face or group declared a match, and then the put goes to every
  link and every group. The tokio engine alone adds zenoh's peer routing step after it (a peer
  that ended its initial declarations without a match is not written to); it is not the filter and
  it does not look at groups. Part B (5) adds the verdict per link.

## 3. One name space for links and groups

A set names unicast links and multicast groups together, so both are `LinkSlot`s of one space.
The groups get slots: the rule "a multicast group is a link no slot names" goes, in both engines,
so that a set means the same on either.

- **The ranges.** The slots are numbered by the row a link came from, one range per kind, each
  as wide as the build's limit on its rows (`DIAL_SLOTS`, `LISTENER_SLOTS`, `GROUP_SLOTS` in
  `link_restriction.rs`): connect row `r` is slot `r`, listen row `n` slot
  `MAX_STATIC_CONNECT + n`, group `k` slot `MAX_STATIC_CONNECT + MAX_ADMIN_LOCATORS + k`. A build
  whose three limits sum past 64 does not compile. `zext/links.h` states the slots as
  `ZEXT_LINK_SLOT_DIAL(r)`, `ZEXT_LINK_SLOT_LISTENER(n)`, `ZEXT_LINK_SLOT_GROUP(k)` over the
  build's `ZEXT_LIMIT_*`, so a program names a slot by its row and kind, never by its number.
  The slots past the three ranges name no link of the session's and are free for a table of peers.
- **Unicast.** Each connect row is a slot of its own: a link that walked the connect list is the
  slot of the row it reached, named as the link comes up, so an entity can pick one of two
  endpoints of one list. A listener's slot is fixed when the listener is configured (its row in
  the listen list), not by its index among the ports open now, which shifts when a port breaks.
- **Groups.** The group in row `k` of the session's configured list of groups is the `k`-th group
  slot, and a group past the build's `MAX_SESSION_GROUPS` names no slot, so only an entity that
  states no set reaches it. The cooperative engine keeps it in the group face's link
  (`link_sets::group`), which a fan-out's `Reach` tests a group by as it tests a face, before
  the write filter's match of that group under `write-filter-scope = link`. The name of a group in the configuration,
  and whether `LINK_SLOTS` grows, are decided by the work on several multicast groups per
  session (branch `mgroup-1201`), which owns the mapping from a configured id to a
  `LinkSlot`. This design takes the mapping from there and does not restate it.
- **A link the program attaches** (the application-driven transport, `docs/design/app-driven-session.md` on branch
  `app-step-1130`)
  states its slot when it is attached; one that states none has no slot, and only an unrestricted
  entity uses it.
- A caller names a link by the configured id; the door resolves ids to slots once, when the
  entity is declared, and refuses an id the session does not hold.

### 3.1 A peer named by its zid

The links one port accepts share the port's slot, so a set can name "every peer of port 1" and
cannot name one of them. A deployment that knows its peers by zid names each in a table of the
config, a row a zid and the slot the program gives it: `zext_config_set_peer_slots(config, rows,
count)`, rows of `zext_peer_slot_row_t { zid, zid_len, slot }`, lent as
`zext_config_set_link_sets` lends its sets (kept by pointer and count, readable and unchanged
while the config or a session opened from it stands). The table has no document form: a zid is
known to the program that holds the rows, and a lent table costs no copy, no heap and no limit,
as the closed key set the program lends does. Several zids may share a slot: the slot is then
that group of peers.

- **A face has two names.** The slot its making gives it (dial role, port, group) and, once its
  handshake names a zid the table holds, that row's slot. A set admits the face when it names
  either, so a set naming port 1 still reaches every peer of port 1, and one naming the peer's
  slot reaches that peer alone, on whichever port its link came in and whether this end dialled
  it. The peer's name is written when the face comes up, before its declarations are replayed
  to it and before anything is sent on it, so no row meets the face under the port's name alone
  first; it is cleared when the face's link goes, so the dial role's next link is named afresh.
- **One number, one thing.** A peer slot is a number the session derives for nothing else: the
  open refuses a table whose slot is the dial role's (0), a port's (1 and the port's row) or a
  group's (32 and the group's row), and a table that names one zid twice, so a set's bit never
  means two kinds of link. The config's door refuses a row of no zid, a zid past 16 bytes, a slot
  past 63 and a reserved byte set, with the config left as it was. The open refuses a table on a
  session whose `entity-link-restriction` is off, as no set would read it.
- **Every kind of entity at once.** Nothing is added to a declaration: the set is the existing
  `links` member of each declaring door's options (subscriber, queryable, publisher, querier,
  token, liveliness subscriber, get, put), so declaring a subscriber or a queryable to chosen
  peers, and a put that goes to a chosen list of peers, are a set made of their slots
  (`zext_link_set_from_slots`). The answers that name a link by its slot (`zext_link_get_facts`,
  matching link by link, a token's state) keep naming it by the slot its making gave it.
- **Engines.** The cooperative engine takes the table in its config (`CoopConfig::peer_slots`),
  judges it there against the slots of the session's own links with the refusals that cost nothing,
  before the open takes anything, and reads it as each face comes up. The pico ABI is that engine's alone, so
  no other engine is asked; the C ABI's door is a later step over the same engine call.
- **Capability.** `peer-slots`, off by default, as zenoh-pico has no such table; it implies
  `switch-doors`, since a slot is reached only through a set. A build without it has no door.

## 4. A: the cooperative engine honours a set

### 4.1 A face knows its slot

The slot is a fact of the face from its creation, so it is kept with the face, as a `FaceLink`
byte in the face's record, beside a second byte for the slot a peer's zid gives it once its
handshake names one (3.1):

- the dialled face: slot 0;
- an accepted face: the slot of the listener that accepted it, carried from `Listening` through
  the accepted link (`next_accepted`) into `accept_face` / `take_face`;
- a group's face: the group's slot (3);
- an attached face: the slot its attach stated, or none.

### 4.2 Rows hold their set and receive with the face

The session tables' rows hold the entity's `RowLinks` in place of `RowLinks::ANY`, and the
cooperative engine's receive passes the face's `FaceLink` in place of `FaceLink::UNNAMED`. The
checks of the shared application half (`row.links.admits(face)` in the sample dispatch, the query
dispatch, the interest answer, the local token and the liveliness subscriber) then run as they do
for the tokio engine: nothing new is written there.

### 4.3 What is sent goes to the set's links only

| Operation | Where it fans out now | Change |
|---|---|---|
| put, delete, filtered put, plain put | `put_on_links`, `put_on_faces`, `mark_faces_up`, `send_on_links`, `put_on_group_rows*`, `publish_to_groups` | skip a face or group whose slot the set does not allow; stop refusing `Links` (keep refusing a retry and the all-or-none form) |
| declare and retract (subscriber, queryable, token, liveliness subscriber) | `declare_row` → `announce_row` → `announce_on`, `tell_group`, `retract_at` | announce and retract on the allowed faces and groups only |
| replay to a face or group that comes up later | `begin_replay`, `tell_turn`, `emit` | replay a row to the face only if its set allows the face's slot |
| liveliness subscriber's interest, group re-ask | `ask_liveliness_subscriber`, `ask_group` | ask on the allowed faces and groups only |
| get, liveliness get | `ask_legs` (`FaceWires::up_wires_on`, `groups_reached`) | ask the allowed faces and groups only; stop refusing `Links` |

The engine implements the port's `declare_entity_on_link_set` and `get_on_link_set` and reads
`PublishOptions.links` and `QueryOptions.links`, so the cooperative engine answers the same calls
the tokio engine does. A matching listener keeps counting every face, as the tokio engine does.

### 4.4 Where a set is stated

- **Pico ABI.** One options value for every declaring call, so a new kind of entity does not need
  a new door: `zext_link_set_t` (a set of slots), built from slots by
  `zext_link_set_from_slots(slots, count, out)` and, once the configuration names its links, from
  configured ids by `zext_link_set_from_ids(session, ids, count, out)`, and stated as the `links`
  member of the options of `zext_declare_publisher`, `zext_declare_subscriber`,
  `zext_declare_queryable`, `zext_declare_querier`, `zext_liveliness_declare_token`,
  `zext_liveliness_declare_subscriber`, `zext_get` and `zext_put` (`crates/wz-capi-pico/src/
  link_sets.rs`, `publication.rs`, `get_end.rs`). Each is the upstream call with its options
  struct as one more argument and refuses a set while `entity-link-restriction` is off, as the C ABI doors do. They are admitted
  by the capability `switch-doors`, whose ABIs include pico, and the profile
  `configs/profiles/host-peer-ext.conf` turns it on. A querier keeps its set in its place; an
  entity hands its set to the engine in the one declaration request every kind is declared by
  (`wz_capi_port::DeclareRequest::links`).
  A publisher's handle is pico's block of four words, full on a 32-bit target, so its set is kept
  by the engine's record of its write filter (`FilteredRequest::links`,
  `SessionEngine::limit_write_filter_links`), and every put and delete of it that states no set
  of its own goes by that set into its `Reach`. Such a publisher is not planned: a plan sends to
  every face.
- **Configuration document.** A deployment that fixes its sets at design time numbers them
  (`zext_config_set_link_sets`, or `{ links }` under `zext/link-sets`, beside `zext/key-ids`)
  and names each entity's set by number in the entity's own row of the closed key set
  (`zext_key_set_entity_t::link_set`). The set is the entity's, not its key's: an entity declared
  without a set takes the one its row names, the row of its kind on exactly its key, with no
  search by key expression, so two entities whose keys overlap keep sets of their own; a row
  that names none, and an entity the key set does not declare, keep `Any`. This is how a program
  written against the upstream API gets the split without a code change.
- **Named sets** (`named-link-sets`). A set of the document may name group rows by their ids
  (`{ groups: ["cell", "site"] }`) beside its slots, and bear a name of its own (`name`). Names
  are the document's and the composer's: the composer turns an entity's set name into the number
  its key set row carries, and the open turns each group id into the slot of the group its row
  joins (`session_groups::slot_of_id`, the order `session_groups::admit_at_open` joins them in),
  so a session keeps a table of slots and reads it by number, never by name. Two sets may name
  one row; an id no row has refuses the open.
- The policy's help text loses "Only the tokio engine reads this policy".

### 4.5 How a set is read

- **A rule per entity** (`entity-link-rules`). With no rule a face is on an entity's set where the
  link it came through, or the slot the table of peers (3.1) gives its node, is named: either name
  admits it. A rule, fixed at the declaration and kept in the entity's row
  (`wz_session_core::link_restriction::RowLinks::ruled`, judged by `RowLinks::admits`), reads
  the two as conditions that must both hold (`PATH_AND_PEERS`), admits only the peers the table
  names (`REGISTERED_ONLY`, with `PATH_AND_PEERS`), or lets a subscriber hear every link while its
  declaration goes to its set alone (`HEAR_ALL`). `EVERY_LINK`, stated alone, keeps the entity on
  every link whatever set its row of the key set names; it is read at the declaration
  (`EntityLinks::with_set`), whose row is the row of no statement. The pico ABI states it as
  `link_rule`, appended past the base of the options of the subscriber's, queryable's, querier's,
  publisher's and token's declaring doors, so a program built before the member states none; a reserved byte set, a bit
  no rule names, and any rule in a build without the capability are refused by name.
- **No rule of a liveliness subscriber.** Its declaration refuses one by name
  (`SessionTables::declare`), and the pico ABI's options of it have no member to state one. A row
  is told a token only where no other link it hears says the key, and that is decided once, at the
  hold that changed the token (`KeyHolders`): a set of slots, exact for a row that reads a link by
  either name. Under two conditions the answer is of the links one by one, and a token told to more
  rows than one hold pins is handed under several: asked again under the later ones, a second link
  that began to say the token in between would have each of the two news passed over for the other,
  and one that ended would have its end told twice. A rule here needs the answer of the first hold
  kept for each row still to be told.
- **Not here: a publisher held back on a link until that link has its history.** That is the
  publisher's end of the gate `link-history-gate` keeps (`wz_session_core::link_gate`), whose
  subscriber's end the advanced subscriber holds: closed as a link comes up and opened once the
  history the link owes the entity is in. Both ends are one rule, so the publisher's end is built
  on that gate and that name, not as a gate of its own. The publisher knows the link a put goes on
  and keeps a gate per link; the subscriber knows the node a sample came from and keeps one per
  node, closed only as the node is first reached. At either end a second link to a node stops
  nothing of the first.

## 5. B: a write filter per link

### 5.1 The verdict per link

The filter keeps its one verdict per entity (the call still returns `Z_OK` when nothing
matches anywhere, and a matching listener still hears the session-wide answer), and adds a second
question at the send: of the links the put may use, which ones have a peer that declared a match.

- A unicast face is sent the put when its peer's declarations (`remote_subscribers`, for a
  querier `remote_queryables`) match the key.
- A group is sent the put when a member of THAT group declared a match. Its members' declarations
  are already kept in the group face's own tables; the send asks those, not the session.
- A face or group whose peers do not declare is always sent the put: a group whose declarations
  are not `Mapped`, and every link when the deployment states that nothing is declared (5.2).
  Today one such group opens the filter for every unicast link too; with the filter per link it
  opens only itself.

The scope is a policy, because it changes what goes on the wire: `write-filter-scope`, with
`session` (the default, zenoh-pico's behaviour: one verdict, every link), `link` (5.1),
`off` (5.2) and `peer-told` (5.4). Both engines read it.

### 5.2 Deployments without declarations

When keys are bound by fixed ids and peers declare nothing, a filter that waits for a declaration
holds every put back forever. `write-filter-scope = off` sends every put to every link its set
allows and asks no interest. A group's `declarations` already says the same for that group alone.

### 5.3 The tokio engine

The tokio engine computes the same per-link answer with the same rule (unicast face by its peer's
declarations, group by its members'), in `write_filter_active` and `fan_out_with`. Its peer
routing step stays, since it is zenoh's routing and not the filter: it runs under every value, so
this engine reads `peer-told` as `session`.

### 5.4 The peers that said they want none (`peer-told`)

Two peers tell each other all they hold as their link comes up, and then that this was all (the
`DeclareFinal` of the initial interest). From then on a subscriber such a peer did not declare is
not there. zenoh's peer routes every put by it, a publisher's or not
(`zenoh/src/net/routing/hat/peer/pubsub.rs` @ `fn compute_data_route(`): to the faces with a
matching subscriber and to those whose initial interest is not finalized. zenoh-pico's peer writes
every put to every peer.

`peer-told` is that rule in the cooperative engine, on by default for zenoh and zenoh-c. A put
passes over a unicast face when three facts hold: this node and the peer met as the peer hat's two
north-bound ends (`UpFacts::peer_hat`), the peer ended its initial declarations, and none of its
subscribers meets the key. A router, a client, a peer that never sends the end, and every group are
sent the put.

It is a value of the same policy and not a second one. What a filter read and what a link's peer
told are the same declarations, and where a put goes is decided in one place: `Reach::face`,
asked by `EngineState::reaches_face`.

A put a take kept (`HeldPuts`) stands under `peer-told` with the faces that take reached. It is
let go by the version it already stands on, `MatchingRead::written`: a peer's subscriber whose key
meets a filter's, its retraction, and the peer's end each move it, and the hold that moves it
forgets every kept put before it lets go. No mark of its own is added.

Measured cause (`fan-in`, three publishers linked to one another by gossip, one subscriber): each
publisher wrote its put to all three links, two of them to peers that subscribed to nothing.

**Decided: zenoh-pico's builds keep `session`.** With `peer-told` as their default the four images
grow, in bytes of flash (no static RAM in either column):

| image | over main before the value | over main with it, off by default |
|---|---:|---:|
| nostd | +256 | +448 |
| pdef | +416 | +1,216 |
| api | +352 | +1,168 |
| ship | +380 | +1,060 |

The second column is the price, since a build none of whose values asks a peer holds no code that
asks (`Reach::asked`). What it would buy is one write and one read for each peer that subscribes to
nothing, in a session that holds several unicast peers. A session of one link, a client, a group and
a get gain nothing. A build that selects its policies when it runs may take `peer-told` there.

## 6. Tests

- Cooperative engine, A: a publisher limited to one listener's slot reaches a peer behind it and
  not one behind another listener; a subscriber limited to a group is announced on the group only
  and hears a sample from the group and not from a unicast peer; a face that comes up later is
  replayed only the rows its slot allows; a query limited to the dialled link asks only it; a set
  stated while the policy is off is refused by name. `tests/link_sets.rs`'s refusals become these.
- Both engines, one name space: the same set names the same links on either (a shared case run
  on both).
- B: with `link`, a put reaches the one of two links whose peer declared the key and not the
  other, and the one of two `Mapped` groups whose member declared it; a group that does not
  declare still gets every put and no longer opens the unicast links; with `off`, a peer that
  declares nothing receives every put and no interest is sent; with `session` the behaviour is
  pinned as today (the existing tests of `face_table.rs`, `plain_put.rs` and `group.rs`).
- Pico ABI: each `*_on_links` door from C, an unknown id refused, and the configuration rows.
- Peer slots (3.1): two peers on one port, one named by the table, a subscriber limited to the
  peer's slot hears the named peer and not the other, and one limited to the port's slot hears
  both; a face whose peer the table does not name keeps the port's slot alone; the name goes with
  the link; the open refuses a table slot that is a port's, the dial role's or a group's, and a
  zid named twice; the door refuses a row of no zid, a zid past 16 bytes, a slot past 63 and a
  reserved byte set, with the config left as it was.

## 7. Order and what it waits on

1. The group slots and the id mapping: the multicast group work (`mgroup-1201`).
2. A face's slot in the cooperative engine (4.1); its accept and attach paths are changed by the
   application-driven step (branch `app-step-1130`), so this lands on that step, and the hunks the
   two share are named to its owner first.
3. Rows and receive (4.2), then the fan-out (4.3) and the port calls.
4. The pico doors and the configuration rows (4.4).
5. `write-filter-scope` (5) in both engines.
6. Groups get slots in the tokio engine too (3), with the shared case of section 6.
