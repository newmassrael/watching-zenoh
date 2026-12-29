# A session becomes a node at its first client

Status: steps 1 to 3, 4a and the first two parts of 4b of section 10 are built. Replacement `node-on-first-client`.
Figures marked "in a face" and "in a
declaration" were not read apart: section 3 gives the whole they are part of. Figures marked
"target" are of rows not written yet.

## 1. The rule

A session whose build carries the router is a plain session at its open: its puts and what it
receives do not go through a router. It becomes a node when the first face that is placed SOUTH of
it comes up. For a peer under the default partition that is a client and nothing else.

- Upstream builds the client region in every gateway at its start
  (`zenoh/src/net/routing/gateway.rs` @ `regions.push(Region::default_south(WhatAmI::Client));`),
  and places a remote by the two modes (`zenoh/src/net/runtime/region.rs` @
  `fn compute_auto_region`): a client of a peer is south, a peer of a peer is north on both sides.
  A region with no face routes nothing, so a node made at the first south face answers as one made
  at the open.
- One rule for every ABI. No ABI states whether its peers are nodes; the value that let one do so
  (`ListeningPeers`, only ever on an unlanded branch) is not brought to main.
- A router, and a config that states `gateway/south`, open as nodes as they do now.
- A node is not turned back when its last south face leaves; upstream keeps the region too.
- A build without `router` has none of this: 0 bytes of code and of reservation.

## 2. The storage policy that holds it

The one there is: `wz_session_core::bounded::Storage`, with the engine's `FacePolicy` and
`RowPolicy` as its value (`crates/wz-capi-coop/src/lib.rs`). The router's tables take `S: Storage`
and are written once.

| What the router needs | In the policy now | Missing |
|---|---|---|
| rows of a declaration, an alias, an interest | `Storage::Pooled`, `Storage::Ids` over `row_pool` | nothing |
| face rows that stay where they are put | `Storage::SlotColumns` | nothing |
| key texts | `Storage::Key`, `Storage::Keys` (`key_arena`) | nothing |
| the graph of a link-state region | `GossipStore` (`crates/wz-router-core/src/gossip/rows.rs`), one body over fixed, held and growing rows | links' weights and trees |
| finding declarations by a key that intersects | none | an index of rows by chunk |
| routes kept by key | none | a fixed count of route rows |

The value `Heap` is the growing form (zenohd's preset, whose storage T7 decides); `Lent` and
`Region` are the planned one. The logic does not read which.

`routing-table-sharing` is a second, independent choice: how readers and a writer share the
tables, and not where the rows lie (section 5).

A general allocator over a reserved span (`wz_heap::tlsf`) under today's `Arc`s was weighed and is
not taken. It would keep every block of section 3; the span that never fails for blocks of mixed
sizes is the live bytes times the logarithm of the largest block over the smallest (Robson, 1974),
so no limit of the plan names it; and running out would refuse whatever asked last, not the
declaration past its limit. `Arc` also takes no allocator in stable Rust.

## 3. What the tables take now, and what replaces it

Blocks are counted from the source, for the first of each kind in an empty table under `rwlock`.
A peer node with no face is 152 allocations, 12,736 bytes held after them (`wz-capi-coop`,
`router,host-pages`). The other readings are of the router's tables alone, over the test's face
(8 bytes), with the token tables built:

| What is held | Blocks | Bytes |
|---|---:|---:|
| a peer node, no face | 130 | 10,692 |
| the first client face | 13 | 1,160 |
| each client face after it | 8 | 624 |
| 1 / 8 / 64 / 512 subscribers | 37 / 151 / 1,167 / 8,993 | 3,517 / 9,743 / 64,095 / 503,335 |
| 1 / 8 / 64 / 512 queryables | 37 / 159 / 1,175 / 9,001 | 3,525 / 10,095 / 64,863 / 507,751 |
| 1 / 8 / 64 / 512 tokens | 44 / 180 / 1,348 / 10,200 | 3,841 / 10,892 / 71,716 / 551,516 |
| 1 / 8 / 64 / 512 aliases | 2 / 9 / 65 / 513 | 163 / 664 / 5,200 / 41,488 |
| a kept route to one face | 15 | 758 |

From the 64th to the 512th a subscriber takes 17.5 blocks and 980 bytes, a queryable 17.5 and 989,
a token 19.8 and 1,071, an alias 1 and 81, for a key of 15 bytes. The tests that print them:
`what_the_tables_keep_of_the_heap_by_what_they_hold` and `the_bytes_of_each_record_of_the_tables`
(`wz-router-core`), `what_becoming_a_node_takes_of_the_heap_by_its_faces` (`wz-capi-coop`).

| Type | Blocks now | Bytes | Replaced by |
|---|---|---|---|
| `PersistentMap` | 1 for an empty map's root | 32 the handle | no map: a column of the row it was keyed to, or the index |
| its entry | 1 (`Arc<Entry>`), and the node's `Vec` of slots; a node and a `Vec` more where two hashes share a level | in a declaration | the row itself |
| `RouterFaceState` | 1 | 112 | a face row at the session's own face place |
| `FaceRuntime` | 1, and 1 each for the gate's wake, the chain flags and the room flag | 240, the three beside it in a face | columns of the face row; the flags are bits of one word |
| `AliasRoutes` | 1, then a table and a `Vec` for the first alias routed | 48 | a route number beside the alias in its row |
| alias table (`keyexpr_table`) | 1 table, and 1 `String` an alias | 81 an alias | the alias rows the peer already has (section 4) |
| `ClientStore` declaration | an entry in `by_face`, one in `by_key`, the holders' map and the id map in it, the text, a chunk of the log | 980 a subscriber, with its index nodes | the declaration row the peer already has, with two links |
| `KeyexprIndex` node | 1 `Box<str>`, 1 entry, 3 roots of its own maps, for each chunk | in a declaration | one index row a chunk |
| `ChangeLog` | 1 chunk of 64 entries, up to 64 chunks | in a declaration | none: a changed key walks the index to the routes it meets |
| kept route | 1 text, 1 list of faces, 1 entry | 758 | one route row, its faces a bit each |
| takeover (`hand_over`, `adopt`) | a `Vec` and a message for each declaration, encoded and read back | none stays | none (section 4) |

## 4. One holder of what a peer declared

A session reserves at its open the rows of everything its peers may declare
(`SESSION_MAX_REMOTE_DECLS` a plane, `SESSION_MAX_PEER_KEYEXPR_ALIASES`,
`SESSION_MAX_INBOUND_SUB_INTERESTS`). Today a node leaves those rows empty and holds the same facts
again in the router. The replacement keeps the rows and changes who holds them:

- As the session becomes a node, the pools of its peers' rows pass whole to the router's tables.
  From then on the router reads and writes them, and the session none of them: every face's
  declarations are read by the router. Each row stays where it is.
- So becoming a node reserves no second table of declarations, tells the router nothing it must
  parse, and cannot mistake a declaration told before for a new one: the row says what was told.
- A key's text cannot pass with its row. The session's key arena is one thread's at a time, under
  the session's lock (`crates/wz-session-core/src/key_arena.rs`, "One thread"), and the router's
  tables have a lock of their own. The router has a key arena of its own, of the same
  `KEY_ARENA_BYTES`; the takeover copies each distinct key into it once and gives the session's
  back. A key that does not fit is refused as the arena refuses one now.

New rows, beside the pools:

- **Declaration links**: 8 bytes a declaration row: the index row of its key, and the next
  declaration of the same key.
- **Index row** (target 32 bytes): one a chunk of a key: its chunk's text by place and length, its
  parent, first child, next sibling, next in its hash chain, and the first declaration of each
  plane. A chunk is at least a byte and its slash, so `KEY_ARENA_BYTES / 2` rows hold every chunk
  the arena can: no limit of its own is needed. Children are found by a hash of (parent, chunk)
  under the router's keys, as a remote chooses both.
- **Face row** (target 64 bytes): region, zid, send state. One a face place.
- **Route row**: the key's hash and length, the version it was computed at and a bit a face.
  `MATCH_MEMO_SLOTS` of them a plane, direct mapped, as the receive cache of the session is. A key
  that finds its slot taken is computed by a walk of the index, and never refused.

Limits: faces, declarations, aliases, interests and key bytes are the open's, and nothing new is
named. Where a node's `ROUTER_MAX_*` states less than the pool holds, it refuses first, as it does
now. Past either, the refusal is the session tables': dropped and counted.

## 5. Versions, and when an old one is used again

The question that decides whether a reservation is possible at all.

**`rwlock`, which the coop engine and every preset run: one version.** Rows are written in place,
under the write guard, which no reader holds beside. A route is read, and its sends are made, under
the read guard. So a face's or a declaration's row is free for reuse as soon as the write that
removed it ends, and the bound is one copy. A route
row holds face places, and the memo is emptied of a face's bit by the write that removes the face,
so no route keeps a row (the route's `Arc` of each face goes). A face's row alone waits for more: four holders
outlive a guard under `rwlock` today, and step 1 has to give each an answer:

| Holder outside the guard | Where | Answer |
|---|---|---|
| a chain of fragments sent off the router's threads, with the lane's mark | `router_forward/egress.rs` @ `fn send_chain_off_thread(` | the mark is a bit of the face row's word, beside the count of the faces the row has held. The chain takes its mark away by one compare and exchange of that word, which does nothing once the row holds another face, so a chain does not keep the row |
| a source that waits at its gate | `router_forward/egress.rs` @ `fn gate_of(` | the wait is on the face's place and generation; a face that leaves wakes it |
| the waker a destination's link calls once it has room | `router_forward/egress.rs` @ `room_waker` | the same place and generation; one that names a past generation does nothing |
| a reading of every face with the tables let go (counters, close, status) | `router_forward.rs` @ `fn with_links<R>(` | walks the places, taking one face's link at a time |

**When a face's place is given to another face.** The faces lie in one span of as many places as
the open lets the session have, and a route names a face by its place. A route used to hold the
face's state by a count, and the count did one thing a place does not: it kept another face from
being reached through the route once the first had left. The rule in its stead:

- a face that leaves gives up its place in the write that takes it out of the tables, and the place
  is *retired*, not free: no register takes it;
- a retired place is free once no read of the tables that began before that write is still held.
  Under `rwlock` that is so when the write ends, as a write starts after every read before it and a
  delivery holds its read from the route it reads to its last send. Under `snapshot` it is so once
  the versions published before the write are let go. `deregister` waits for that before it returns
  (`TablesHold::synchronize`), and gives the place back then;
- the write that retires a place takes it out of every route the tables keep, so a read that starts
  after the write finds no route that names it. A leg kept for an alias is served only from the memo
  the tables hold, and the write gives them another;
- what holds a place outside a read (a chain sent off the router's threads, a source at its gate, a
  link's waker) keeps beside it the count of the faces the place has held, and not the face's id: the
  engine names a face by its session's row, which another link takes. The count and the marks are one
  word, so a mark is made or taken away by one compare and exchange, and one of an earlier face
  changes nothing. Nothing is sent on the strength of a mark.

**Retired places do not pile up.** The session keeps a face's row until `deregister` has returned, so
the places held and retired together are never more than the session's face rows, and there are as
many places. A new face is then neither refused nor made to wait for a retired place: a link past
`MAX_FACES` is closed unread, as it is without a router. What waits is the thread that takes the face
out, as it does now, for the message each older read is routing.

A generation compared at each send was weighed and is not the rule. The compare and the send are two
steps: the face could leave and another take its place between them, and the message would go to the
new one. It would also be paid by every send. The rule is paid by the faces that come and go, and a
send reads nothing for it.

Proof: every order of two threads, one that delivers through a route it has read and one that takes
the route's face out and seats another. No message sent through the old route reaches the new face,
under either sharing. Red with a retired place given out at once. A second scene has a chain end
after its destination's place was given away, beside a chain of the new face on the same lane: the new
face's mark stays. Red with the mark taken away without the count.

**`snapshot` over planned rows: two copies, never more.** Today its retired versions are a list
with no bound, freed as readers let them go. The choices:

| Scheme | Bound on what is not yet reclaimed | Why or why not |
|---|---|---|
| epochs (Fraser, 2004) | none: one reader that stays in its epoch stops all reclamation | a read here may wait for a link's room |
| hazard pointers (Michael, 2004) | proportional to the reader threads | the program chooses its threads; no limit of the plan names them |
| two instances, "left-right" (Ramalhete and Correia, 2015) | exactly one copy beside the published one, however many readers | taken |

Readers count themselves into the published copy and wait for nobody. A writer writes the other
copy, publishes it, waits for the last reader of the old one, and brings that one up to date. The
planned tables name their rows by number and hold no pointer, so bringing it up to date is a copy
of the rows the write marked, not a second run of the write. The cost is stated: a writer waits for
the readers under way, as it does under `rwlock`; readers do not wait for the writer, which is what
`snapshot` is for. The reservation doubles, in pages not touched until a node is made.

This is not built in this replacement: no preset asks for `snapshot` over planned rows, and a build
that states the two together is refused by name until it is. `snapshot` over `Heap` stays as it is.

## 6. What is reserved, by case

Reserved at the open of a session that can have a south: the build carries `router`, the session is
a peer, and it listens (a client never accepts, so a peer that only dials meets none).
`F` faces with the dial's, `D` declarations a plane, `K` key bytes, `R` route rows a plane.

| Part | Rows | Bytes | default peer: F 1,001, D 16,016 | 10 faces: F 11, D 176 | 1 face: F 2, D 32 |
|---|---|---|---:|---:|---:|
| peers' rows | the session's own pools | 0 new | 0 | 0 | 0 |
| declaration links | 3 D | 8 | 384,384 | 4,224 | 768 |
| index rows | K / 2 | 32 | 191,744 | 191,744 | 191,744 |
| index chains | 8,192 | 2 | 16,384 | 16,384 | 16,384 |
| face rows | F | 64 | 64,064 | 704 | 128 |
| route rows | 2 R | 16 + a word a 64 faces | 2,304 | 384 | 384 |
| router's key arena | 1 | K | 11,984 | 11,984 | 11,984 |
| destinations' queues | F | 128 | 128,128 | 1,408 | 256 |
| pending queries | Q = 8 F + 16 | 16 | 128,384 | 1,664 | 512 |
| their branches | Q | 12 | 96,288 | 1,248 | 384 |
| the branches' chains | Q | 2 | 16,048 | 208 | 64 |
| total (target) | | | 1,039,712 | 229,952 | 222,608 |
| session that cannot have a south | | | 0 | 0 | 0 |
| build without `router` | | | 0 | 0 | 0 |

K is the default 11,984 and R the default 8. In the small cases K decides the size: a build that
states fewer key bytes reserves less in proportion. A link-state region's graph is not in the
total: it is reserved only for a config that has such a region. The default peer's sum is 8,864
bytes under 1 MiB; one that passes it is asked about first. How two of the parts are held:

- **A destination's queue cannot be reserved as it is.** It holds copies of messages, up to 256 KiB
  a destination and 64 MiB a node (`EgressBudget`), and gates the source once that is full. The
  form to reserve keeps no copy: a source is gated at the first destination with no room, its frame
  stays in the receive buffer the open gave its face, and what is kept is where the frame is read to
  and a bit a face still owed. Upstream parks the receive task of that link the same way. For the
  default peer: 1,001 rows of 128 bytes. What a gated source can no
  longer send past a slow destination is a cost to measure. A declaration owed to a face is not
  kept as a message either: its row says whether that face was told.
- **Pending queries** are counted by two limits the open reads now. `MAX_PENDING_FINALS` (1,024 on a host) is the
  queries a session may owe the end of an answer, one more being refused and counted before
  anything runs: a query forwarded for a face is one the node owes that face the end of, so it is
  taken once a face. `MAX_PENDING_QUERIES` (16) is what the session's own gets may have waiting, and
  is added once, so that a session asks as many as a node as it did before. The rows are one pool:
  a face may hold more than 8 while others hold fewer.
  A query's row is its asker's face, request id, QoS and deadline and the count of its branches; a
  branch's is its query, the face it went out by, the id it was given there and the next of its
  chain: an answer names its branch by face and id, and a face that serves many askers has as many
  branches, so a list a face would be walked for each answer. A query whose branches do not all find a row is refused before any is sent, its end is sent
  to the asker and it is counted. Upstream bounds neither, so this is a difference, and the test of
  it states the count. A build with `shared-key-ids` keeps the key a query named beside its row, and
  that is not in the total.

**An image with no pages** pays the total as RAM, and only where it turns `router` on.

**A peer with no client pays no resident page.** The rows are laid after everything the open writes
and start on a page of their own; zero is their empty state (`ZeroEmpty`), so the open writes none.
Shown by `tests/peer_open_memory.rs`, which lists the resident pages of the arena
(`print_written_pages`): the same listening peer opened with and without the reservation has the
same resident bytes, asserted and not only printed. This holds where the arena's pages come fresh
and said zero; an ABI whose memory is not said zero writes it at the open.

### 6.1 A destination with no room

Which messages stop their source, and for how long, is upstream's rule:

| Message | Upstream | Here |
|---|---|---|
| best effort, or congestion control `Drop` | waits `wait_before_drop` (1 ms; a fragmented one up to `max_wait_before_drop_fragments`, 50 ms), is dropped and counted, and marks its priority congested: the next such message is dropped at once (`io/zenoh-transport/src/common/pipeline.rs` @ `let (wait_time, max_wait_time) = if msg.is_droppable() {`) | the same, by the link's own send. The source is not stopped |
| reliable and `Block` | the receiving task waits up to `wait_before_close` (5 s) | the source's reading stops, its frame stays where it was received, and the destination is marked owed |
| reliable and `BlockFirst` | one a link and priority waits on a thread of its own; another waits `wait_before_drop` for that place, then is dropped and counted (`io/zenoh-transport/src/unicast/universal/tx.rs` @ `if msg.congestion_control() == CongestionControl::BlockFirst {`) | the source is not stopped: the message keeps the link's own send, as a droppable one does, and the one that waits has its priority's place at the destination's link (`crates/wz-session-core/src/session_actions/first_waits.rs`), eight a link and none of them the open's to size. With the place taken the next is dropped and counted once its `wait_before_drop` is spent. A build whose links keep no such place (no `link-pipeline`) sends it as `Block` |

**After `wait_before_close`** upstream closes the destination and not the source
(`io/zenoh-transport/src/unicast/universal/tx.rs` @ `fn handle_push_result(`): the link is marked
disabled at once, so every later send to it fails without waiting, and it is torn down with no Close
frame, which could not leave either. Here: the first owed mark on a destination starts its deadline;
at the deadline the destination leaves the tables, its bit is cleared in every source's row, and
each source with no bit left reads on. So a source is stopped by one slow destination for at most
`wait_before_close`, and by several at once for no longer, as their deadlines run together.

**Two nodes that stop each other.** Each has stopped reading the other because the other's link has
no room, and neither link drains. Upstream has the same circle, and the same thing ends it: the
deadline. So the claim to prove is not that the circle cannot form but that it always ends, by room
or by the deadline, and that nothing else is lost to it:

- what a stopped face is sent goes on: KeepAlive and Close do not wait behind an owed message;
- what a stopped face sent is not read past the kept frame, so its KeepAlives are not either. Its
  lease does not run while this node is the one not reading;
- its Close, or the end of its link, is acted on when it reads again, at most
  `wait_before_close` later. The end of the link seen by the driver is acted on at once.

Proof, through every order (`every_schedule`): two nodes, each with a source and a full link to the
other. Every order ends with both reading again or the full link closed at its deadline, no lease
expired, and a KeepAlive sent in each stopped interval longer than its period. Red with the deadline
taken out, and with the lease left running.

## 7. The transition

One critical section, under the session's lock, in the reader's seat:

1. take the seat, then the session's lock;
2. pass the pools to the router's tables, copy the keys, link and index the rows;
3. give every face that is up its row, and host the session's own entities;
4. set the router's cell and stop the session's own replays;
5. let the lock go. What the new client is owed is told after it.

The router's tables are otherwise never taken under the session's lock. Here they are not yet
published, so no thread can hold them and wait for the session: the order cannot turn into a cycle.

Today the session starts to speak through the router at step 4 of its own (`make_router`) and the
faces are taken over later, one by one (`route_faces`): a put between the two goes to a router that
holds no face. A put also asks whether a router speaks at three places of its body
(`crates/wz-capi-coop/src/engine/push/put.rs`). It has to ask once, in the take of the session that
reads the faces, and carry the answer; else a put that began before the transition can go both ways.

Neither happens in a session of today's main: its one caller outside the tests is the open
(`open_links_until`), which makes the router before any link is up, and the router is never unset.
So there is no put with a face to reach on either side of the change. It becomes reachable with this
rule, and is mended with it.

Proofs, each through every order of the world (`every_schedule`), not a sample of them:

- a put beside the arrival of the first client reaches the peer that was there exactly once.
  Red with the router's cell set before the faces' rows, and with the put asking twice;
- the peer that was there is told each of the session's declarations once over its link's life, and
  so is the client. Red with a declaration's told mark dropped at the takeover.

A third test counts the heap across the transition: 0 blocks, for 0, 1, 2 and 8 faces, with
declarations on each.

### 7.1 What step 4a builds of it

The rows are the growing ones still, and there are no pools to pass, so what the session holds of its
peers is copied, in steps 2 to 4. The copy takes the router's tables and the heap for as long as the
peers declared, and is made outside the session's lock, between two holds of it:

1. The link that comes up to a remote south of the session is held unread by the look that brings it
   up (`Session::hold_first_south`), and the session's own entry is due at once. Nothing the client
   sent is read before the session is a node, so the program waits for the router and not for a lock.
2. The session's entry takes the read slot of every face, so no message a peer sent is under way
   (`Session::become_node`). A slot a callback of the program's holds is asked for again a millisecond
   later, with nothing held.
3. First hold: the session tells its peers nothing more, and what each was told, asked and declared
   is read. What the program declares from here is owed.
4. No lock of the session's held: a router no other thread knows takes the faces, each with what its
   peer holds of the session, and goes on from the numbers the session gave out (its declarations',
   its interests', its queries', its gossip lists'). A gateway the session told nothing yet, as an
   older one has not handled the list that names it, is told nothing by the router until it has
   (`docs/design/gossip-fixed-rows.md` 4.8).
5. Second hold, the critical section of this section: the gets the session has out go to the router,
   and its cell is set. Before it every send is the session's whole, and after it the router's whole.
6. The session's entities are hosted: one its peers hold is not told again, one declared since the
   first hold is told once, and one that went since is undeclared.

**What is handed over is what the peer was sent**, and nothing the session only counts as told: a
client is told a subscriber where an Interest of its asks for it, so one that none asks for is no
row of what it holds, and one that answers an aggregated Interest is that Interest's own
declaration. An id withdrawn that the peer never heard of ends its session where the peer reads it
so (`vendor/zenoh-pico/src/session/interest.c` @ `if (prev_decl == NULL) {`).

**Each row goes where the router gives such a declaration its id.** For a client that is the store
of what it asked for and was told (`future_interest`), and for any other peer the ids of its face
(`declaration_ids`). Kept in a second place beside the store, the session's id 1 and the store's
own first id were two declarations of one number, and the end of the one took the other with it.

**The name of a key goes on.** A key expression the session declared stays declared to the peer that
was told it, and the peer names the key by that id for as long as its link stands, so the router
resolves it on that face as it does the peer's own (`Face::key_spaces`). One whose end the session
owed the peer is withdrawn as the face is settled.

The paths of data pay no atom and no lock. A put reads the router's cell where it read it before, and
a read turn the count of the faces held unread, which a router's session had; a put that names a key
by its declared id reads one flag more, under the hold it has: whether its peers are told nothing for
now. A get that found no room
for its one leg on the router ends by its deadline.

**What is a node from its open**: a peer that listens and is under a namespace or a traffic policy, or
joins a group. The links of the first two would key and judge for themselves what a node leaves to
its router, and have nothing to hand to one made later, so its router does both from the first link
on, with or without a client. The members of the third would be told of the session twice, by it and
by a router made later, so its router holds the group from the open. The same peer listening on
nothing stays a plain session, as no client comes to it.

**What stays a plain session**, as its peers were told by then what a router cannot take back: one
that joined more than one group, as a router holds one, and one that states a policy value its router
does not do (`SessionPolicy::kept_from_node`): entities that name the links they are told on, say.
Each policy's declaration says who does it once a router speaks for the session
(`on_node`, `deploy/wz-config.toml`), so a new policy is judged as it is added. A client of such a
peer reaches that peer alone, as before, and the open of one that listens says so in the log, with
what it stated that keeps its clients apart.

**What a node does by the session's policies**, each read by its router from the policy the session
opened under: an Interest whose id it answered already in the frame, a query's replies held for their
Final, the name of a declaration it takes back, whom its own writes go to, which Interests it answers,
which keys it takes messages on, and the turns a face is told its declarations in. Under `interest-answer` off a peer node ends no question, so it
tells a client unasked what it would have answered, and still answers a liveliness get, which nothing
told unasked ends. A node of the router's own role answers whatever the policy says. Under
`declaration-sync-pacing` a face that comes up, one taken over among them, and a node its tree gains
are told a burst an interval (`router_forward/replay_turns.rs` of `wz-router-core`); what the node says
of its declarations meanwhile goes behind them, so a face reads them in the order they were said.

**What is not passed on.** The nodes the session heard of by its peers' gossip: the router hears them
as the peers tell their lists again.

**The router is made at the open** (4b, part 1): a session that listens and states what node it
becomes makes it once its ports are bound (`Session::ports_bound`), with no face, and nothing speaks
through it until the first client. Its node's ports are told it there and again only where they
changed, as upstream reads the host's addresses where it binds a port. Becoming the node with no face
then takes nothing of the heap. A session with no port makes none, as no client comes to it; one no
client comes to holds a router it never uses until its rows lie in pages it does not touch.

**Until step 4b is whole the faces still take heap at the first client** (section 10).

Its proofs are `tests::router_role::becomes` of `wz-capi-coop`, the two of this section among them.

## 8. After the last client leaves

| Cell | Plain peer | Node, client gone | Verdict |
|---|---|---|---|
| put to one peer, instructions | to be measured | to be measured | dealt with if it loses |
| receive to one subscriber, instructions | to be measured | to be measured | dealt with if it loses |
| resident bytes | to be measured | to be measured | recorded |

## 9. What the replacement deletes

- `ClientStore`, `MeshDeclaredIds`, `KeyexprIndex`'s heap nodes, `ChangeLog`, `RouterFaceState`,
  `FaceRuntime` and `AliasRoutes` as records of their own;
- `PersistentMap` from the tables, for `rwlock` over either storage; it stays only as what
  `snapshot` over `Heap` copies by, until T7 decides that preset's storage;
- `hand_over`, `RouterInbound::adopt` and the messages between them, for the coop engine;
- `route_faces` as a walk that finds a router already speaking.

## 10. Steps

Each lands alone, its tests green, its bytes recorded in the register row. The rows come first: a
session that is a node from its open gains by each. Memory is taken at the open alone once step 4b
is built: between the two a session takes heap at its first client, less of it by each part of 4b.

1. Faces: the face row in place of `RouterFaceState` and `FaceRuntime`; the four holders
   outside a guard answered as section 5 says. In parts, each read by
   `what_the_tables_keep_of_the_heap_by_what_they_hold`:

   | A client face after the first of its region | Blocks | Bytes |
   |---|---:|---:|
   | before | 8 | 624 |
   | a. what outlives the face (its gate's wake, its chains, its room) in one block | 6 | 568 |
   | b. its facts in the table's own entry, its tier a bit in a word for 64 ids | 4 | 512 |

   | step 3: a route names its faces by their seats | 1 | 64 |
   | step 4b, part 2: the first eight faces' places made with the router | 0 | 0 |

   The four after part b were the table's entry, `FaceRuntime`, its marks and `AliasRoutes`. A kept
   route held the runtime by `Arc`, and a face's alias routes other faces' runtimes, so neither could
   move into a row before routes named faces by place. The one left after step 3 was `AliasRoutes`,
   which lies in the seat since: the legs held are of one count of the aliases' changes, which a
   version's row states, so a Put routed by an older version is served none kept for a newer key.
2. Declarations: the pools pass to the router, the index, the router's key arena; the old stores go.
   In parts, by the same reading:

   | A subscriber on a key of its own, from the 64th to the 512th | Blocks | Bytes |
   |---|---:|---:|
   | before | 17.5 | 980 |
   | a. the declaration, its face's list and its key's chunks in rows over the heap | 1.3 | 192 |

   The block left is the key's text. A peer node with no face went from 130 blocks and 10,692 bytes
   to 83 and 9,084 by the same part, and a kept route to one face from 15 and 758 to 7 and 320, as
   the memo's index is the same tree. A key takes one text whatever its depth, and a chunk's node
   names its key by it.

   | A future interest on a key of its own, from the 64th to the 512th | Blocks | Bytes |
   |---|---:|---:|
   | before | 4.7 | 378 |
   | b. an interest, and what it was told, a declaration in the same rows | 2.3 | 272 |

   | d. a brokered interest read from that row, not kept once more by the broker | 1.3 | 159 |

   The two blocks of part b are two texts, the interest's key and the broker's own record of it,
   which part d deletes. A mesh's declared ids are declarations of its faces in the same rows, so
   the router has one owner of what a face declared under an id. A peer node with no face takes 89
   blocks and 9,836 bytes with part b: the first leaf of each new table.

   | A token on a key of its own, from the 64th to the 512th | Blocks | Bytes |
   |---|---:|---:|
   | before | 19.8 | 1,071 |
   | a. its declaration in rows, what the mesh was told in a set of texts | 3.8 | 293 |
   | c. what the mesh was told in the key index, its region the member | 2.5 | 344 |
   | d. one tree of keys for every table, what a mesh was told a mark on the key's node | 1.4 | 228 |

   | A subscriber of a mesh on a key of its own, from the 64th to the 512th | Blocks | Bytes |
   |---|---:|---:|
   | before | 2.0 | 261 |
   | d. its declaration a row on the same tree, as a client's is | 1.3 | 151 |

   Part c took 51 bytes more than part a: what was told stood on a node of its own beside the
   declaration's, on the same key. Part d is the one index of section 4: a key has one node for
   every table of the router, which heads the rows of each. It gives them back, and a token takes
   less than the 293 bytes of part a. Whether a key is declared at all is one lookup too, where it
   was one a table. A peer node with no face takes 89 blocks and 9,084 bytes.

   Two things are left to the steps they are read by. The aliases go into rows in step 3: a Put
   that names one looks its text up and then its route, and a row that holds both is looked up
   once, where rows without the route would be read in more steps than the map of now. The pools
   and the key arena pass to the router in step 4: nothing is reserved for a router before it.
3. Aliases, routes, pending queries and the destinations' queues in rows, their sum settled first.
   Routes name faces by place, so this step deletes `FaceRuntime`, `FaceMarks` and `AliasRoutes` as
   blocks of their own. Finished is no block of the heap a face, and a key found or missed by its
   text at no more instructions than the map before part 2a. That is met over the growing rows, and
   not left to the span of step 4. By `crates/wz-router-core/tests/declaration_cost.rs`, on its
   short key, the others apart by the same:

   | Instructions of one | before 2a | 2a to 2c | 2d | 3c |
   |---|---:|---:|---:|---:|
   | key found | 321.7 | 341.0 | 380.5 | 298.0 |
   | key missed | 261.3 | 284.7 | 300.8 | 255.2 |
   | value a face holds on a key | 602.9 | 561.0 | 583.5 | 511.9 |
   | declaration made and withdrawn | 12,435 | 5,978 | 6,201 | 5,851 |

   What part d added is the reading of whose heads a node has: 23 where a node is read for its head,
   and 16 in a lookup by text before any head is read. The number of a store is not what costs, and
   it cannot be a constant of its caller, as a region has stores of its own and a router as many
   regions as its configuration says. The general reader is: each lookup made a head, with the walk
   over the heads of several stores in its body. So a node says which store it heads for alone, and is
   no store's once it heads nothing; a lookup compares that one number, and the several are read out
   of line. With it, a key's text is compared as bytes, and the chains keep the mask every lookup
   took from their count. It left 332.0 found, 289.2 missed, 533.0 a value and 5,995 a
   declaration on the short key, and a lookup that misses is its hash and one head read.

   So part c takes the hash. A whole key is hashed in one shot, SipHash-1-3 under the router's keys as
   before, with no state kept for text to come (`hash.rs`). A declaration hashes its key once: the
   key keeps its hash beside its text for every table the turn asks (`HashedKey`), a withdrawal by
   id reads the one the key's node keeps, and a key whose hash is at hand is looked for before its
   path is walked. Found and missed are under what they were before part 2a.

   What a face is at run time (`FaceRuntime`) lies in a seat (`router_forward/face_seats.rs`), and the
   face's row of a version, a kept route and an alias's leg name the seat by where it is, 8 bytes, so
   that a Put reads each destination in one load. A face is found by its id once a frame, and what
   is kept to find it again (a frame's run, what is held, a gate) keeps where its row lies too. An
   address of a seat stays good: a run of seats is made once and goes with the last version of the
   tables. A put costs no more than before the seats: `router_hot_path_cost` 71,788 instructions
   where it was 72,083, and `router_congested_fanout_cost` 217,482 where it was 219,272. A
   seat is not one with the row: under `snapshot` a row has a copy a version, and what every version
   writes has one. The seats are made in runs, each twice as long as the one before, so the first
   eight faces take one block and nobody waits for a seat to move. Section 5 says when one is given
   on: `deregister` gives it back after `TablesHold::synchronize`, and a register over an id that is
   held lets the face before go first, as any face goes. What outlives a read (a chain, a link's
   waker, a source at its gate) holds the seat's marks, not the seat, with the count of the faces it
   had held (`face_marks.rs`).
4. In two parts, as the rule mends what a client behind a peer is owed today and reads none of the
   reservation:
   - 4a, the first south face: the rule of section 1 over the growing rows, its transition as section
     7.1 says and its two proofs.
   - 4b, the rows at the open: the rows and the key texts over the reservation in the plan (the
     peers' pools and a key arena of the router's own) with the resident-page test, the copy of 4a
     deleted, and the heap test of section 7 at 0. Then the cells of section 8. In parts, each read by
     `what_a_first_client_takes_of_the_heap_by_the_peers_beside_it` (`router` and `host-pages`):

     | What the first client takes, over a session that becomes no node | Beside 0 peers | 1 | 2 | 8 |
     |---|---:|---:|---:|---:|
     | 1. the router made at the open: blocks | 19 | 85 | 137 | 590 |
     | bytes held | 3,828 | 4,568 | 4,672 | 15,972 |
     | 2. its first faces' places made with it: blocks | 0 | 57 | 100 | 495 |
     | bytes held | 0 | 640 | 680 | 12,764 |

     Before part 1 the router's own came on top: 124 blocks and 12,988 bytes, which are taken at the
     open now. Part 2 makes the first run of seats, the first rows of the faces and their chains and
     each region's place with the router, and keeps them after the last face; reads a peer's zid and
     names a face in a log with no heap; keeps the sessions to shed only for a capacity control that
     asks for them; and lists the faces taken over in the frame up to eight. With `gossip` part 1 took
     4 blocks more, held for no longer than the call: the lists were numbered again with the number
     they had, which moved the routes' version and had their memos made again. A number a list holds
     already is not written, and the readings with `gossip` are the same. What is left is the peer
     mesh's: its lists, built and copied for each face, and the route memos a write of the tables
     makes again.

     The readings are the same whether the node answers its faces' Interests or tells them all it
     holds unasked (`interest-answer` off). That a face is told so is a fact of its row, which has its
     room from the open: the tables of what faces ask for hold no entry for a face that asked
     nothing, nor does the broker of what gateways are asked.

     **Finished** is the heap test of section 7 at 0 for each count of peers, and the rows on the
     reservation: a peer no client comes to holds their addresses and touches none of their pages,
     asserted by the resident-page test of section 6. Until then such a peer holds the router of its
     open on the heap, 131 blocks and 17,724 bytes in that build.
