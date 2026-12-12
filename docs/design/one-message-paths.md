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
receive is split into a control plane, which writes the session's routing state and the plans it
compiles, and a data plane, which finds the Push's delivery plan by the id the Push names and
carries it out. A plan is kept for each key a peer declared, compiled when the key is bound and
kept by every declaration after it; no Push matches a row.

### The plan

The session's tables keep one plan for each key a peer declared (the sender's space), in a table
of their own (`session_tables/plans.rs`) of `SESSION_MAX_PEER_KEYEXPR_ALIASES` rows, the most
keys the faces' peers may hold declared at once, taken when the tables are made, so the plans take
no memory of their own to grow. The row of the peer's naming table that holds the id (`id_map`,
`AliasRow`) names the plan, so the scan that finds the id's key finds its plan. A plan holds what
the key decides and nothing a row decides alone, so one plan answers a Push from any face:

| part of the plan | what it answers | compiled from |
|---|---|---|
| the key | what every later declaration of a row is matched against | the peer's declaration of the id |
| the rows | the rows whose patterns meet the key: a bit for each place of the one table of entities | the rows' keys, against the key, as the key is bound and as each row is written |
| the gate | whether the key gate admits the key from the class it was asked for | the key gate, at the first Push from a face of another class, and after it is replaced |
| the owner | the face whose peer declared the key, which the plan goes with | the face's place |

Whether a row named hears the Push (its locality and the links it is limited to) is read off the
row as it is taken: a test of each row the plan names, not a match.

The data plane reads the Push's id, finds its row by the scan the reader already makes (at most the
table's rows, one compare each, `id_map` explains why a scan and not an index), builds the
sample on the plan's key and hands it to each row the plan's bits name, a call begun and ended on
each row's latch as every hand-out does. A Push that names its key by a string or by an id with a
suffix is read as it is now (the pin under the session's hold): the slow path is the undeclared
key, not the cold cache.

Plans are kept on every storage policy whose key is a handle of a key space or a text kept apart
from the row (`Storage::PlanPresence`). The static policy keeps its key's whole buffer in the row,
so a plan there would hold a second buffer for each key: it keeps none, and its peers' messages
walk the rows as before. A key declared while the plans' table is full is refused with its alias,
as a declaration past its table's bound is, so no key a peer names is left without its plan; the
session counts each (`Session::unplanned_keys`).

### The control plane keeps the plans

Every write that can change a plan writes it, so no writer can change the routing state and leave
a plan read as it stood:

| write | where | what it writes |
|---|---|---|
| a row of the one table of entities written | `SubscriberPlace::write_listener` | the row's place in every plan: set where its pattern meets the plan's key, cleared otherwise |
| a row going | `SessionTables::undeclare_listener` | the row's place, cleared in every plan |
| the key gate replaced | `SessionTables::set_key_gate` | every plan's answer of the gate, forgotten |
| the peer declares or undeclares an id | the side's one door to its naming table (`SubscriberPeer::change_alias`, through `PlanDoor`) | that id's plan, compiled once the alias stands, let go with it |
| the face goes | `SessionTables::forget_face_plans` | the face's plans, let go |

A declaration costs the control plane one match of the row against each plan's key; a Push costs
the data plane one scan of the naming table's rows and one walk of the plan's bits, the same for
every key and every traffic shape, and no Push compiles a plan.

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

A plan is its owner (the face's place), its key (a handle of the key arena on the policies that
keep plans), a bit for each place of the one table of entities (`PlannedRows`, `SUBSCRIBER_ROWS`
rounded up to a word of 64), and the gate's answer for one class. The tables keep `SESSION_MAX_PEER_KEYEXPR_ALIASES`
of them for the aliases and the seen keys' rows beside them (`PLAN_ROWS`, the sum), laid out with
the tables' other rows (`RowCount::Plans`); a build that states fewer subscribers keeps fewer
words a plan. The test `a_plan_row_is_its_owner_key_rows_and_gate` holds
a plan to the sum of its parts; what the images carry is read off the size verdict.

### A key no declaration named

A message that names its key by its text, the session's own put, a token and a query have no
alias whose plan holds them. Their key is compiled at the message into a plan of its own, the
same plan an alias's would be, and the message is delivered by it: there is one delivery, by
plan, and no walk of the rows beside it. Where the tables keep rows for seen keys
(`MATCH_MEMO_SLOTS`, `MATCH_MEMO_FIXED_SLOTS` for fixed tables, none where the rows are lent at
open) the plan is kept and written at each declaration as the aliases' are, so the next message
on the key is read off it; a key past them takes the row of the plan the clock's hand finds
unread since it last passed (CLOCK, Corbato, "A Paging Experiment with the Multics System",
1968), so a key read often stays. A message on a key whose plan is not kept, or was let go
between two of its pins, is compiled again: no message is refused for want of a row. The tables
count the messages no plan held and the plans let go (`plan_misses`, `plan_evictions`). The
aliases' rows are theirs alone: a seen key never takes one, and the clock never lets an alias's
plan go. A delivery that may not allocate (the in-place receive path on a growing policy) keeps no
seen key's plan, its key being an allocation.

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
  at the first message after a change; wz keeps a plan per declared key too, but compiles it when
  the key is bound and writes it at each change, so no message pays for a change it did not make:
  the FIB is written by the control plane alone.
- The readers' copies are left-right (Ramalhete and Correia, "Left-Right: A Concurrency Control
  Technique with Wait-Free Population Oblivious Reads", 2015), the read-copy-update family
  (McKenney and Slingwine, "Read-Copy Update", 1998): readers take no lock and the writer, which
  is the control plane alone, waits for them, never the other way.
- zenoh-pico keeps the last keys it matched in an LRU cache (`vendor/zenoh-pico/src/session/subscription.c`
  @ `_z_subscription_lru_cache_get`), cleared at every declaration: the shape this replaces. The
  seen keys' plans are a cache too, but one the control plane writes at each declaration as it
  writes the aliases', so a declaration clears none of them, and a miss costs the one compile a
  message with no cache pays.

### What goes

The per-link keeping of repeated Pushes (`engine/repeats.rs`, `RepeatedPush`, the count of the
rows' moves, the walk that asks its host for repeats) and the run of calls begun once go: the
plan answers every Push on a declared key, the first and the hundredth alike, and needs no memory of
the Push before it. The session tables' receive match cache (`MatchMemo`) and the walks of the
rows a message took beside its plan go with it: a seen key's plan is what it kept. The reading
kept for a read team's Pushes apart (`PushApart`'s naming) is the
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
