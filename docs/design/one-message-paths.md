# The put and the receive of one small message

What one put of 8 bytes and one delivery of it cost the CPU, and the structure that makes both
cheaper than the twin they are compared with. The figures are callgrind instructions per message
of the pthread build, 144 puts a batch, one link, one subscriber; they count what a message runs,
not the socket.

| | twin | wz, pin of 12-09 | wz, main (walked in the code) |
|---|---|---|---|
| put | 1,329 | 3,005 + 232 for its static payload | about 2,300 |
| receive | 561 | 2,697 | about 2,640 |

Main's put no longer takes the session (`put_prepared`): the session's lock, its verdicts, the
decision and the key's copies, about 720, are gone. Its receive is the pin's but for the let-go's
memo of its inputs.

## The idea

Between two messages of one stream nothing changes but the payload, and wz derives everything
again for each. The twin does not: it keeps the bytes before the payload and the place they go to.
So wz keeps them too, on both sides, as an exact-match cache in front of the general path (an
inline cache, as a compiler's call site keeps the last receiver it met): a hit compares once and
does the message's own work; a miss runs the general path, unchanged, which fills the cache. One
general body stays; nothing is decided twice, because what the cache holds is what that body
decided, and what it stands on moves an epoch the hit reads.

## Put

| step | what | saves | put after |
|---|---|---|---|
| P1 | a payload no deleter releases holds no block: its own words say its bytes stand, so none is taken or given back, and its clone reads on where they lie | 350 | 1,950 |
| P2 | a prepared put whose faces each hold a frame open in the caller's window is appended to it: head, payload length, payload, under the conduit's lock, before a room, a deadline or a frame is thought of; in the form whose faces each keep a place to send under (`face-send-places`) | 890 | 1,060 |
| P3 | the prepared put is asked for first, before the put's way, answer and passes are laid out; in the form whose faces each keep a place to send under | 150 | 910 |
| P5 | outside a window: the frame's header and the head written into the slot in one walk (`push_whole` with the head), no encoder called through a pointer | 450 of an unbatched put's 2,780 | |

P2 is safe because an open frame is the general path's own answer to every question it skips: the
link was up, the limits settled, the room there. What can move since, the send gate, a congestion
close, declarations owed to the face, a blocking sender waiting for the face's room, deferred
sends and a Control frame left open, is read (one load each). A frame that cannot take the message
whole leaves it to the general path.

## Receive

A Push's delivery is decided where what decides it changes, not where the Push arrives: the
receive is split into a control plane, which writes the session's routing state and compiles from
it a delivery plan for each key a peer declared, and a data plane, which finds the Push's plan by
the id the Push names and carries it out. The data plane decides nothing and matches nothing.

### The plan

A face keeps one plan beside each id its peer declared a key expression under (the sender's
space), in the row of the peer's naming table that holds the id (`id_map`), whose rows are fixed
when the build is made (`MAX_PEER_KEYEXPR_ALIASES`, 16 by default), so the plans take no memory of
their own to grow:

| part of the plan | what it answers | compiled from |
|---|---|---|
| the key | the sample's key | the peer's declaration of the id |
| the rows | the subscribers the key reaches from this face: a bit for each place of the one table of entities | the rows' keys, localities and links, against the key and the face's link |
| the gate | whether the key gate admits the key from this face's class | the key gate |
| the face | the class, the link and the far node a sample names | the face's handshake |

The data plane reads the Push's id, finds its row by the scan the reader already makes (at most the
table's rows, one compare each, `id_map` explains why a scan and not an index), builds the
sample on the plan's key and hands it to each row the plan's bits name, a call begun and ended on
each row's latch as every hand-out does. A Push that names its key by a string, by an id with a
suffix, or by an id the table has no room for is read as it is now (the pin under the session's
hold): the slow path is the undeclared key, not the cold cache.

### The control plane compiles, through one door

Every write that can change a plan goes through a door that recompiles what it changed, so no
writer can change the routing state and leave a plan standing on the old one:

| write | door | what it recompiles |
|---|---|---|
| a subscriber's row written | `RowsDoor::written` | the bit of that row in each plan whose key the row's key meets |
| a subscriber's row going | `RowsDoor::going` | the bit of that row, cleared in every plan, before the row's slot is touched |
| the key gate replaced | `RowsDoor::gated` | the gate of every plan |
| the peer declares or undeclares an id | the face's naming table | that id's plan |
| the face's link comes up or goes | the face's events | the face's table, emptied |

Each change costs the control plane a bounded walk (the plans of the face, or the rows of the
session), with the session's lock held, as a declaration costs now. The data plane's cost per
message is bounded the same for every key and every traffic shape: one scan of the naming table's
rows, one walk of the bits.

### Readers apart from the control plane

Where a read task beside the program's calls reads with nothing of the session held, the plans
are read the way the published rows are read now (`engine/published.rs`): left-right, two copies,
the control plane writing the copy no reader holds, turning the readers to it and waiting until no
reader holds the other before writing that one the same. A row is cleared from every plan before it
goes, and the clearing returns once no reader holds a copy that names it, so a row a plan names
stands while a reader holds the plan. The turn of the readers from one copy to the other is the
one generation the plans have: a reader never compares a count of its own. Where the session's
lock is held across a link's step, or where one thread runs the session, the plans are read in
place, one copy, as the tables are.

### What the plans cost in memory

A plan is the rows' bits, one word of 64 bits for each 64 places of the table of entities
(`MAX_SUBSCRIPTIONS`, 100 by default: two words, 16 bytes), and the gate's verdict; its key is the
naming row's own. Written per face as `P` plans (`MAX_PEER_KEYEXPR_ALIASES`, 16 by default):

| form | copies | a plan | a face, at the defaults |
|---|---|---|---|
| one copy, read in place (the one-lock form, one thread, every `nostd` image) | 1 | the bits and the gate beside the naming row: 24 bytes | 16 x 24 = 384 bytes |
| read apart (a read task, a read team) | 2 | the id, the key's address and length in the key arena, the bits and the gate: 48 bytes | 2 x 16 x 48 = 1,536 bytes, and the face's class, link and far node once a copy |

The key a copy names stands as the rows do: the peer's undeclaration clears the id's plan in both
copies, and returns once no reader holds one that names it, before the key's row of the arena is
let go. An MCU build that states one subscriber (`WZ_LIMIT_MAX_SUBSCRIPTIONS=1`) keeps one word of
bits a plan. Every figure is held by a test of `size_of` in the commit that makes the type.

### Why compiled, and not a cache of what was seen

- Linux removed the IPv4 routing cache in 3.6 (2012) and routes every packet by its compiled
  forwarding table (`fib_trie`, the LC-trie of Nilsson and Karlsson, "IP-address lookup using
  LC-tries", IEEE JSAC 17(6), 1999): a cache's cost depends on the traffic's shape, and traffic
  that misses it on every packet costs the most, so its worst case is not bounded by the table. A
  vehicle network's budget is per message at the worst, so the plan is what every message pays.
- Control and data planes apart, the data plane executing what the control plane decided, is the
  forwarding element's structure (RFC 3746, the ForCES framework; RFC 7426, the SDN layers): the
  RIB decides and the FIB it compiles forwards.
- Upstream zenoh's router keeps a route per declared resource (`zenoh/src/net/routing/dispatcher/resource.rs`
  @ `pub(crate) fn get_or_set_route<T: Clone>(`, versioned by the tables' `routes_version`), computed
  at the first message after a change; wz compiles it at the change, so no message computes one.
- The readers' copies are left-right (Ramalhete and Correia, "Left-Right: A Concurrency Control
  Technique with Wait-Free Population Oblivious Reads", 2015), the read-copy-update family
  (McKenney and Slingwine, "Read-Copy Update", 1998): readers take no lock and the writer, which
  is the control plane alone, waits for them, never the other way.
- zenoh-pico keeps the last keys it matched in an LRU cache (`vendor/zenoh-pico/src/session/subscription.c`
  @ `_z_subscription_lru_cache_get`), cleared at every declaration: the shape this replaces.

### What goes

The per-link keeping of repeated Pushes (`engine/repeats.rs`, `RepeatedPush`, the count of the
rows' moves, the walk that asks its host for repeats) and the run of calls begun once go: the
plan answers every Push on a declared key, the first and the hundredth alike, and needs no memory of
the Push before it. The reading kept for a read team's Pushes apart (`PushApart`'s naming) is the
plan's too. A face that joins a second link to its peer keeps one table, as it keeps one naming
table, so the joined links' Pushes are planned as the first's.

## Size

The caches are host forms': the MCU images must not grow, which each step's reading of the three
images (`size_verdict`) says. P1 is the common code's and is weighed there; P2 and P3 are the
form's whose faces each keep a place to send under. The receive's plans are every form's: their code
replaces the matcher's walk on a declared key, and their memory is the table above.

## What is not this document's

The record's decoder (`docs/design/receive-one-reader.md`) and the get's send
(`op-cost-declare-get-open.md`). The steps of that document's put section that P2 and P5 carry
out are its 8, 21 and 22.
