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

A Push's delivery is decided once for every change of what decides it, not at every Push: the
receive is split into a control plane, which writes the session's routing state and moves its
epoch, and a data plane, which finds the Push's delivery plan by the id the Push names and carries
it out. A plan is kept for each key a peer declared and compiled by the first Push read through it
at an epoch other than the one it was compiled at; every Push after it, until the next change,
matches nothing.

### The plan

The session's tables keep one plan for each key a peer declared (the sender's space), in a table
of their own (`session_tables/plans.rs`) of `SESSION_MAX_PEER_KEYEXPR_ALIASES` rows, the most
keys the faces' peers may hold declared at once, taken when the tables are made, so the plans take
no memory of their own to grow. The row of the peer's naming table that holds the id (`id_map`,
`AliasRow`) names the plan, so the scan that finds the id's key finds its plan. A plan is read
only for a Push that names its key by the id alone, so the Push's key is the plan's and the plan
keeps none:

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

Plans are kept on every storage policy whose key is a handle of a key space or a text kept apart
from the row (`Storage::PlanPresence`). The static policy keeps its key's whole buffer in the row,
so a plan there would hold a second buffer for each key: it keeps none, and its peers' messages
walk the rows as before. A key declared while the plans' table is full gets no plan and walks;
the session counts each (`Session::unplanned_keys`).

### The control plane moves one epoch

Every write that can change a plan moves the epoch of the subscribers' rows and of the key gate,
the one the receive match cache is read under (`LocalSubscribers::epoch`), so no writer can change
the routing state and leave a plan read as it stood:

| write | where | what it moves |
|---|---|---|
| a subscriber's row written | `SubscriberPlace::write_listener` | the epoch |
| a subscriber's row going | `SessionTables::undeclare_listener` | the epoch |
| the key gate replaced | `SessionTables::set_key_gate` | the epoch |
| the peer declares or undeclares an id | the side's one door to its naming table (`SubscriberPeer::change_alias`, through `PlanDoor`) | that id's plan, bound once the alias stands, let go with it |
| the face goes | `SessionTables::forget_face_plans` | the face's plans, let go |

A plan keeps the epoch, the class and the link it was compiled for, and a Push that reads it at
another (`PlanRow::answer`) compiles it again: one walk of the rows, the walk a Push on an
undeclared key makes, and the plan stands for every Push after it. A change walks no plan, so a
burst of declarations costs the control plane nothing per plan, and the data plane pays one walk
for each key a Push names after it. The data plane's cost per message between changes is bounded
the same for every key and every traffic shape: one scan of the naming table's rows, one walk of
the bits.

### Readers apart from the control plane

Where a read task beside the program's calls reads with nothing of the session held, the plans
are read the way the published rows are read now (`engine/published.rs`): left-right, two copies,
the control plane writing the copy no reader holds, turning the readers to it and waiting until no
reader holds the other before writing that one the same. A reader holds nothing it may write, so
the plans it reads are compiled by the control plane into the copy no reader holds, and a row goes
only once no reader holds a copy that names it, so a row a plan names stands while a reader holds
the plan. The turn of the readers from one copy to the other is the
one generation the plans have: a reader never compares a count of its own. Where the session's
lock is held across a link's step, or where one thread runs the session, the plans are read in
place, one copy, as the tables are.

### What the plans cost in memory

A plan is its face (the face's place, and the class and the link it was compiled for), the epoch
it was compiled at, and its answer:
a bit for each place of the one table of entities (`PlannedRows`, `SUBSCRIBER_ROWS` rounded up
to a word of 64), or the counter of the gate's refusal. The tables keep `SESSION_MAX_PEER_KEYEXPR_ALIASES`
of them, laid out with the tables' other rows (`RowCount::Plans`); a build that states fewer
subscribers keeps fewer words a plan. The test `a_plan_row_is_its_face_epoch_and_answer` holds
a plan to the sum of its parts; what the images carry is read off the size verdict.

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
  at the first message after a change; wz keeps that shape, a plan per declared key versioned by
  the epoch of the rows and the gate, so a change walks no plan and a key no Push names is never
  compiled.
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
form's whose faces each keep a place to send under. The receive's plans are every form's but the
static policy's: their code replaces the matcher's walk on a declared key, and their memory is the
plans' table above.

## What is left

- The static policy walks the rows for every Push (`Storage::PlanPresence` is `Absent` there).
  Once the MCU receive cell is measured against zenoh-pico, a loss there is answered by a plan
  designed for the static policy, one that does not keep a second key buffer.
- The per-link keeping of repeated Pushes (`engine/repeats.rs`) still stands beside the plans;
  it goes as "What goes" says, in a change of its own.
- The plans are read in place, one copy, under the session's hold; the two copies for readers
  apart from the control plane are not built yet.

## What is not this document's

The record's decoder (`docs/design/receive-one-reader.md`) and the get's send
(`op-cost-declare-get-open.md`). The steps of that document's put section that P2 and P5 carry
out are its 8, 21 and 22.
