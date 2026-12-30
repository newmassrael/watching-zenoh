# Gossip in the rows a session's open reserved

Status: reference, 2026-12-07.

A peer's gossip held in the rows its session's open reserved. Steps 1 to 5 are built (section 6);
the rulings are section 8, and `crates/wz-router-core/src/gossip/rows.rs` owns the table.

## 1. What is read

The pico C ABI on the cooperative engine takes no memory of the heap after a session opens
(`deploy/no_heap_ratchet.json`, its `about`). A peer that gossips broke that as a face came up
on it. A client's face was closed first: a client is not gossip's, so nothing of it is built or
held (`crates/wz-router-core/src/gossip.rs` `takes_face_of`). A peer's or a router's face is
gossip's, and no reading held it: the dialler of the no-heap program was a client.

Two readings now hold it.

- `crates/wz-capi-pico/tests/c/pico_no_heap_after_open.c`: the dialler dials a second time, as a
  peer, once its client closed and its own count ended. The listener counts through both, so
  its families (`nostd-subscriber`, `nostd-mt-subscriber`) hold a client's face and a peer's. No
  family is added: the dialler's second session opens after its count, as an open reserves a
  session's memory, and what it does after its open the listener's side does too.
- `crates/wz-capi-coop/src/tests/gossip.rs`, on the engine in the simulated world, the counted
  session read on the test's thread and the others the world's:
  - `a_peer_that_gossips_takes_a_peers_face_with_nothing_allocated_for_gossip`: a listening
    peer as a peer's face comes up on it, with gossip against without. 45 allocations against
    14 (seed 0x5eed0001).
  - `a_peer_told_of_a_node_dials_it_with_nothing_allocated_for_gossip`: a peer that holds its
    face to a hub is told of a second peer by the hub and dials it; without gossip the test
    dials it (`CoopEngine::attach_face`). 85 allocations against 10.

Both tests are compiled where what the peers add is held to the build's rows (not
`grow-with-peers`). That is every build of the pico ABI: only `wz-capi-c` turns the feature on,
and it needs `std`.

## 2. Where the heap is taken

Every site below runs after the open, on a face that comes up or a list that is read.

| What | Where |
|---|---|
| the far end's zid, copied to a vector | `crates/wz-capi-coop/src/engine/gossip.rs` `gossip_identity` |
| the session's listeners, each a text, in a vector | same file, `gossip_face_up` |
| the row of the face, a leaf of a map | `crates/wz-router-core/src/gossip.rs` `face_up` |
| the node of the far end, the session's own links, the edge | `crates/wz-routing-graph/src/lib.rs` `add_link_bound`, `insert_node`, `rebuild_edges` |
| the list a face is told: its entries, their links and locators | same file, `make_link_state`, `build_new_link_bootstrap`, `build_link_added_delta_for_existing`, `build_reflood_for` |
| the list's bytes, its extension list, the copy of the bytes into the message | `crates/wz-session-core/src/linkstate_oam.rs` `build_linkstate_oam_owned` |
| what is owed: the lists and the nodes to dial, each a vector of owned values | `crates/wz-router-core/src/gossip.rs` `Effects`, `GossipDial`; the engine's `SessionGossip` |
| a copy of each list for each leg it is sent on | `crates/wz-capi-coop/src/engine/gossip.rs` `carry_gossip` |
| a list that is read, made an owned message | same file, `hear_gossip` (`InPlaceRecord::to_message`) |
| the list decoded into owned entries | `crates/wz-session-core/src/linkstate_oam.rs` `try_parse_linkstate_oam` |
| the far end's names for the nodes (a map a link), the entries resolved, the nodes and locators kept | `crates/wz-routing-graph/src/lib.rs` `convert_to_local_link_states`, `process_linkstates_peer_to_peer` |
| the node a dial is under way to, its zid a vector | `crates/wz-capi-coop/src/engine/gossip.rs` `dialled` |

The graph is `LinkstateNetwork`: a petgraph graph, hash maps and vectors, written for a router's
regions, where it also computes trees. A peer's gossip runs on it as one of its two objects
(`NetObject::Gossip`). Its storage is the allocator's throughout, so no part of it can be lent
rows; the sites above are not a list of leaks to plug one by one.

## 3. What a peer's gossip holds and decides

Read from wz's port, which carries the pin's anchors where each rule is written.

Single hop (the default, `scouting/gossip/multihop` off):

- A node for the session and one for each node it holds a face to or was told of: zid, role,
  sequence number, whether it is a gateway, the locators it advertised, and the links its own
  entry named. A node told of is kept until a link goes down, when every node no chain of
  advertised links leads to from the session is let go (`remove_link`,
  `remove_detached_nodes`).
- A link for each face: the far end's zid, whether it announced itself south of this node, and
  the far end's own numbers for the nodes it names (`Link`, `set_zid_mapping`).
- A new face is told every node, by zid, with the locators of the session and of its direct
  neighbours, and the session's links only where the face leads to a gateway
  (`build_new_link_bootstrap`); the faces that lead to a gateway are told of the new link
  (`link_hears_link_added`, `build_link_added_delta_for_existing`).
- A list that is read registers the far end's numbers, then takes each entry under the
  sequence gate, keeping locators an entry does not restate
  (`process_linkstates_peer_to_peer`); what it changed is passed on to each face, never a
  node's own entry to that node, and only the entries of direct neighbours
  (`build_reflood_for`, `gossip_reflood_admits`).
- A node that is new or updated, is not held by a face, advertised a locator and whose role the
  policy admits is named to dial (`GossipTable::received`).

Multihop (`scouting/gossip/multihop` on) takes the other ingest (`process_linkstates`): links
ride every entry, the entries of every node are passed on, a destination a link names and the
graph does not hold is introduced as a node, and the nodes an update detaches are let go.

## 4. Decision

A peer's gossip is one table of rows, written for the pin's `Gossip` object alone, and held as
the session holds what its peers add: at the build's rows where the build fixes them, a node
past them refused; grown past them on the allocator where the build grows with its peers.

### 4.1 The axis is the one the peers' rows already turn on

`crate::PeerGrowth` (`crates/wz-capi-coop/src/lib.rs`) is `FixedTable` or, with
`grow-with-peers`, `GrowingTable` (`crates/wz-session-core/src/table_growth.rs`): one choice
for a group's members, their fragments' buffers and a face's peers, "since they hold the same
population". The nodes gossip names are that population. No new feature and no new policy: the
table takes the growth as a type, as `MulticastDispatcher` does.

### 4.2 The table

In `wz-router-core` (`gossip/rows.rs`), with no I/O, no lock and no `std`.

- Node rows, the first the session's own: zid, role, sequence number, the sequence number that
  last set its links, the gateway bit, its locators in locator rows of `LocatorText`
  (`MAX_LOCATOR_LEN` bytes each), and its links as a list of node rows. A list, not a bit a
  row: the list is what the entry's parts lend the encode (`LinkstateLinkParts`), and a link
  points only at a row the table holds.
- Face rows: the face's id, the zid of its far end, whether it is linked, the far end's role,
  the south bit, and the far end's numbers, each beside the zid it stands for. A number keeps
  the zid, not the node row: an entry stating its zid is taken only under the number it
  registered, and a node row may be let go of between two lists.
- The rows are a store's (`GossipStore`): the fixed store of step 2 holds arrays of the sizes of
  4.4, and the growing store of step 5 holds the same rows in vectors. Each store gives the
  scratch the encode borrows (the parts of a node's locators and links) from its own rows.
- The dials under way are a list of the engine's gossip, each the zid dialled and the face it
  was dialled as, as many as the face rows, since a dial is a face. Not a column of the node row:
  a node is named to dial by zid and locators, its row possibly let go of in the same turn
  (4.3), and the dial is of the node that was named.
- The session's listeners are written into its own node's locator rows as each face comes up,
  from the links' listening endpoints, with no text of the heap between.

### 4.3 Lists are read where they lie and written where they leave

- Read: the record's own view (`InPlaceRecord::oam`), and the generated walk of the list
  (`LinkstateListView` and `LinkstateView` of `out/wz-codecs`), entry by entry, three times:
  the first pass registers the far end's numbers, the second takes the entries, as
  `convert_to_local_link_states` passes twice so that a link naming a later entry resolves, and
  the third sets each node's links from the entry that last set it, so a link names a node an
  entry after it introduced. Nothing is decoded into an owned list.
- Written: from the rows through the generated parts (`LinkstateParts`, one entry at a time,
  after the list's count as `wz_codecs::vle` writes it), as a push is written from its parts
  into the sink of its frame (`crates/wz-session-core/src/session_actions.rs`), by a send of an
  OAM whose body is an encoder. No codec is written by hand: an entry's bytes are the codec's,
  and a list is its count and its entries, which is the list's own encode.
- Owed: a list is decided under the session's lock and sent once it is let go of
  (`carry_gossip`). What is owed is kept as its encoded bytes, each with the face it is for, in
  a span of the session's arena reserved at the open, as the advanced caches' ring is
  (`cache_bytes` of `crates/wz-capi-coop/src/arena.rs`). The bytes are those the pin would have
  sent at that moment, so nothing changes in what a peer reads or in which order. The session's
  turn reads the records owed so far past the lock while the table writes after them, one
  reader at a time; once it is done, what was owed meanwhile moves to the span's start
  (`begin_carry`, `end_carry` of `crates/wz-capi-coop/src/engine/gossip/held.rs`).
- Named to dial: a record of the same owed span, the node's zid and the locators it had when
  it was named, in the order the table names them. Not a node row: a later list of the same
  turn may let the row go, and the dial is of the node that was named.
  The dial reads those locators and dials the first the session begins a dial to
  (`dial_named`), as now.

### 4.4 Bounds

Two limits are new, declared in `deploy/wz-config.toml` beside MAX_FACES and
MAX_LOCATOR_LEN, both sizing a session's reservation and both read only by a build with
`gossip`:

- the nodes a session's gossip holds beside its own, 16 by default;
- the locators it keeps of one node, 4 by default.

The face rows are the session's faces (`MAX_FACES` and the dial role's). A face's numbers for
the nodes are as many as the node rows. The owed span is derived: the longest list the rows can
write, once for a new face and once more for what is passed on. Upstream bounds neither count,
so each default is a size wz states, with its reason, as `MAX_GROUP_MEMBERS` does.

### 4.5 Past a bound

The session goes on past each of them, and each is a value a reader finds: a count of its own
among the gossip's counts, raised once for each thing refused. Nothing is dropped silently and
nothing is cut short.

| What does not fit | What happens | The count it raises | Why that |
|---|---|---|---|
| a node told of, no node row free | not kept, not named to dial | nodes refused | a node that is not recorded is told of again by the next list that names it |
| the far end of a new face, no node row free | the face is held unlinked, as one with no zid is: told nothing, its lists dropped | neighbours refused | the face itself is the session's and is not refused for gossip's sake |
| a locator past a node's locator rows | skipped whole, the rest kept | locators refused | a node is dialled at the first of its locators a dial begins to, so the first kept are the ones read |
| a locator longer than a locator row | skipped whole, the rest kept | locators refused | `MAX_LOCATOR_LEN`'s own rule: skipped, never cut short |
| a number of the far end past the face's rows | the entry is dropped | entries refused | as an entry with an unresolvable number is |
| a list longer than the owed span, or the span full | not sent | lists unsent | a node that cannot be told rather than one that is lied to; the growing store's bytes grow instead |
| a node named to dial, the span full | not dialled | dials unsent | the node is named again by the next list that changes it, and a dial cut short would be to nowhere |

The counts are read as the answers to Scouts are (`ScoutAnswerCounts`,
`CoopEngine::scout_answers`), one value of all of them for a session. A door of the C ABI for
them is not part of this change.

### 4.6 Multihop

The same rows carry it: links are already a list of node rows, the nodes an update detaches are
found by a walk of those lists from the session's row, and a destination a link names is
introduced as a row. A session whose document states multihop opens at every tip of main, as it
does now: the engine moves to the table for both in one landing (section 6, steps 3 and 4), so
no tip refuses the key and none runs one of the two on the graph of the heap beside the other
on the rows.

What multihop changes in the table is the graph's link-state ingest and flood, each read off
`LinkstateNetwork`:

- An entry is taken only when its sequence number is newer; it restates the role and the
  gateway bit, and its links are taken with it, so a node they name that the table does not hold
  is introduced then, with no role and sequence number 0, and counts among the nodes the list
  made new. The nodes no chain of links reaches are let go of once the list is read.
- A new face is told every node with its links; the faces already linked are told the new node
  and the session's links, or only the session's links when the far end was already held.
- What a list changed is passed on to every face but the far end's own entry: a new node whole,
  an updated one by its links, and to the face the list came on only the new.
- Every node's locators ride its entries.

The nodes one entry introduces take rows in the order the entry lists its links, in both
stores (4.7).

### 4.7 One body, two stores

Step 5 puts the growing form on the same table: the store of `grow-with-peers`
(`GrowingGossipStore`) holds the same rows in vectors and owes into bytes that grow to hold
every record (`Owed::growing`), so no list is unsent for want of room. Both stores number rows
alike (the row freed last first, else the first fresh one, else a row added past the last), so
the same events give the same records, byte for byte. A test drives the table over the fixed
store and over the growing one with the same events (faces up and down, lists read, in seeded
meshes of peers and a router, single hop and multihop, and a gateway that hears the session's
links) and compares what each owes, list bytes and nodes named, and the rows each keeps once a
link goes down (`gossip/rows.rs`, `the_growing_store_answers_what_the_fixed_store_answers_*`).
It took the place of the test that held the table to the graph's body of the rules while the
two stood.

Where the table differs from the graph on purpose:

- A node let go of forgets the sequence number that last set its links; the graph keeps it by
  zid, so a node that comes back is held to a number of a node that left.
- A number a list restates resolves, in that whole list, to what it last states; the graph
  resolves an entry before the restatement to the earlier one.
- A node a list changes twice is passed on and named to dial once for each of new and updated;
  the graph lists it as often as it changed.
- The nodes one entry introduces take rows in the order the entry lists its links; the graph
  takes them in the order of its hash map, and writes a node's links in that order, the table
  in the order of its rows.

### 4.8 A region is handed over to a new gateway by its answer, and what comes twice is known

What crosses into a region of peers reaches a peer by one of the gateways it is linked to, and each
gateway works out which by the links it knows of the peer. An older gateway that has not read the
list naming a newer one reads itself the peer's only gateway, and one that has read it leaves the
peer to the newer one where that is the greater. No message orders two links; a link orders its own.
So told in one order a message in the gap comes by both, and told in the other it comes by neither.
Once and none lost is at least one copy sent and a receiver that knows the second.

**At least one copy** (`wz_router_core::gateway_handover`). The peer declares to the new gateway at
once, and behind the declarations asks it for the tokens alive on a key no node declares one on. The
Final that ends the answer says it holds them. Until then the lists the older gateways are told leave
the peer's links out, so they go on carrying; only then are they told of the new link. No time bounds
this: a gateway that never answers costs nothing. What the peer itself puts is not sent to the new
gateway before the older ones were told, so it goes north once. In a session the face's rows hold
where each gateway stands (`engine/gossip/gateways.rs` of `wz-capi-coop`); in a node the router's
faces do (`router_forward/handing_over.rs`), and go on where the session it was made of stood.

**A receiver that knows the second** (`wz_router_core::heard_again`). A peer linked to a gateway and
to another node keeps the names of the last 256 publications it heard, each with the link it came by
first, and of those it sent, which an older gateway may carry back to it: its key, whether it is a Put, and its timestamp or its source with its payload. A name that
comes again by another link is dropped; by the same link it is the publisher's to send twice, and is
handed on. A name the ring let go of is heard twice, never lost.

What is promised of a peer of a region with gateways, and what is not:

- A publication that carries a timestamp or a source is heard once, and none is lost, while a gateway
  comes or goes, by the peer that sent it as by another.
- One that carries neither may be heard twice while its receiver is linked to fewer of the region's
  gateways than its sender is known to be. Nothing on the wire says that two copies are one: a router
  stamps the copy it carries and the direct one stays bare. Upstream hands both on too. A publisher
  that stamps, or states its source, is heard once
  (`a_put_of_a_neighbour_is_known_by_what_it_says_of_itself`).
- In the gap a put that every link is to take or none goes to both gateways, and so does a get in a
  build that writes it under the session's lock: it may be asked twice, and its replies are joined as
  those of two queryables are.
- A router further north that has not read the new gateway's declarations when the older one goes
  sends it nothing yet; that is the convergence of the north, and the peer cannot see it.

A gateway that is a peer's first, a second link to one gateway and a link to a peer are handed
nothing over. A peer that runs the link-state extension declares along a tree and is left as it was.

Its proofs are `tests::router_role::two_gateways` of `wz-capi-coop`, which has the network hold what
each gateway is to read, and the unit tests of the two modules.

## 5. Sizing

Estimates from the row shapes, about 25 KiB a session that gossips. The landing of steps 3 and
4 replaces them with what the open reserves for gossip, read off the session's plan.

- A node row: about 56 bytes and 72 a locator row. At 16 nodes beside the session's own and 4
  locators a node, about 5.7 KiB.
- A face row: about 16 bytes and 9 a number. At the pico preset's 10 faces and the dial role's,
  16 numbers a face, about 1.7 KiB.
- The owed span: a list of every node with its locators, twice: about 9.7 KiB at the same
  values.
- The ring of the publications heard (4.8): 256 cells of 32 bytes, 8 KiB, at any size of the rest.
- The dials under way: a row for each, `MAX_FACES + 1`, which the open leaves unwritten.

The reservation is made only by a session that gossips (a peer or a router of a build with
`gossip`, whose document does not turn it off). The plan names it in five rows, `gossip nodes`,
`gossip links`, `gossip heard`, `gossip owed` and `gossip dials`; where the tables take their memory on use they are counted
and taken as the open fills them. A build whose regions are laid out when it is compiled (the
pico preset's) reserves the rows in each region whose shape may gossip (`PlanShape::gossiping`),
and such a region admits a session that does not gossip as well; a region without them refuses
one that does. The three images the size lanes read
(`nostd`, `pdef`, `api`) are built without `gossip`, and every line of this change is behind
that feature or one it turns on, so their target is no byte.

## 6. Steps

1. Session core: a link-state list read through its view and written from its parts, and the
   send of an OAM whose body is an encoder. Held by byte parity with `build_linkstate_oam` on
   the lists its tests carry, and by a counted test that neither direction allocates.
2. Router core: the table and its rules, single hop, both growths compiled, the fixed one used.
   Held by the test of 4.7, and by a test of each row of 4.5.
3. Multihop on the table, held by the test of 4.7 under a policy that states it.
4. Cooperative engine: `SessionGossip` over the table where `PeerGrowth` is fixed; the span in
   the plan; the two limits; the counts. The two readings of section 1 turn green here, and the
   program's leg with them. Steps 3 and 4 land as one (section 4.6).
5. The growing form on the same table: the cooperative engine's session gossip of
   `grow-with-peers` and the tokio engine's gossip plane each hold the table over the growing
   store, and the graph's body of the session's rules (`GossipCore`) is gone with the test that
   held the table to it, which the test of 4.7 replaces. `LinkstateNetwork` keeps its `Gossip`
   arms: the router's north peer hat runs the pin's `Gossip` object of `hat/peer` in its own
   graph (`router_forward`), as upstream's peer hat holds it beside the routing graph.

Each step is a tip of its own, in that order. Steps 1 to 5 are written.

## 7. What this leaves

- The admin space's answer to a `linkstate` query builds a text (`graph_text`,
  `linkstate_regions` of the engine). It is taken when a query asks, not as a face comes up;
  whether an admin family of the ratchet reads it was not established here.
- A router of the cooperative engine dials what its regions' link-state names through the same
  door (`dial_gossip_named` from `engine/router_role.rs`). That build grows with its peers and
  keeps the vector form of a named node.

## 8. Rulings (2026-12-07)

1. The axis is `PeerGrowth`: every build of the pico ABI is the fixed form and `wz-capi-c` the
   growing one. No new switch.
2. No tip of main refuses multihop or loses it: the engine's move to the table lands with
   multihop on it (section 4.6).
3. The two limits, 16 nodes and 4 locators a node. What is past either is a count a reader
   finds, never a silent drop (section 4.5). The sizes of section 5 are estimates until the
   landing of steps 3 and 4 measures the reservation.
4. Step 5 is part of this change: two bodies of the session's rules are not left standing. The
   router's north peer hat keeps the `Gossip` arms of its graph, as upstream's `hat/peer` does:
   that graph is the router's, read by its routes.
