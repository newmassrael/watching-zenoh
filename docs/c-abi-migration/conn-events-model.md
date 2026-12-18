# Connection events: the formal model against the engine, and the parts the ruling left open

Status, 2026-11-28. The model is `docs/formal/conn-events/` (`ConnEventsService.tla`, the promise;
`ConnEvents.tla`, the protocol; one configuration per part; `models.json`), written and run by
hand by the formal track after the owner's second ruling on CN4
(`docs/c-abi-migration/feat-conn-scout.md`, section 8). Since 25c40fbc26 it also states an
inductive invariant, `IndInv`, proved by Apalache at three sizes for every length of execution,
and section 4 is written against it. Sections 1 and 2 read that copy, at 25c40fbc26. The formal
track's run of R1 to R8 came back the same day (0fbcc9a1f3); section 4.1 reads it against the
engine at this lane's base (9a858b26e4). This file holds two things the model's
README asks of wz: its assumptions about the engine, each read against the code at this branch's
base (8d1720b2cf), and a design for each of the four parts the ruling left open. Section 3 opens
with DEC2, the decisions of 2026-11-28 on two of those parts, and section 4 is the one request to
the formal track that follows from the comparison and from DEC2. It edits no section of
`feat-conn-scout.md`.

Vocabulary: the model's "announce" is the engine's taking a change out of its place
(`Core::take_face_change`); its "slot" is one of the two halves of a place's `Untold`
(`face_plane::Untold`); its "deliverer" is the caller holding the plane's hand-out
(`FacePlane::hand_out`, `Telling`); its "listeners" are the hub's listener rows
(`connectivity::Table`), which the plane reaches through its one watcher, the hub's sink.

## 1. What the model checks, and at what bounds

Two places, two listeners, two threads, three changes (four for `HoldUntilDelivered`). The promise:
a listener registers at one instant between two announcements; it is handed an attach for every
place whose face is attached as the announced changes stand, then every change announced after,
each place's changes in order, none twice (`InOrder`, `AtMostOnce`), and no place holds more than
two changes undelivered (`SlotBound`). Every change owed is handed out under the deliverers'
fairness (`Delivered`), and a state with nothing left to deliver stays reachable (`Quiet`).
Apalache proves the inductive invariant `IndInv`, and through it `SlotBound`, `InOrder`,
`AtMostOnce` and `AnnouncedByNumber`, at places/listeners/threads/changes 2/2/2/3, 2/2/2/4 and
3/3/3/6, for every length of execution (the model's README); progress and `Refines` stay TLC's,
at its bounds.

## 2. The nine assumptions against the code

| # | Assumption of the model | What the code does | Holds? |
|---|---|---|---|
| 1 | one lock: an engine step, a take, a finish and a registration are each one atomic step | five locks: the core lock (`CoreLock`), the plane's order lock (`Queued<K, Order>`), the plane's watchers lock, the hub's table (`Connectivity::listeners`) and each listener's `gate` and `replay` mutexes (`connectivity.rs:765-770`) | no |
| 2 | an engine step reports at most one change | a step may report several, at several places (section 2.2) | no |
| 3 | the stepping thread tries to deliver after its step, and a change's slot is freed when its last listener returned | every door that steps or declares calls `CoopEngine::deliver` (`engine.rs:8813-8818`; call sites `engine.rs:10354`, `11753`, `12176`, `12294`, `12511`, `13241` and others); the slot is emptied at the take (`face_plane.rs:138-155`, called at `engine/told.rs:207`), before any listener is called | the first half yes, more often; the second no |
| 4 | a place is attached again only once its detach slot is empty, which in the model is at delivery's end | a taken face's place is kept until its departure is taken out (`engine/told.rs:146-148`, `430-444`, `464-472`); the dial role waits in `Departing` until `DepartureTold` (`link_life.rs:575-581`, `640-643`), read as "the place holds no departure untold" (`engine.rs:5591-5597`); a group's admission counts the rows that hold an untold change (`engine/group.rs:236-254`, `multicast_dispatch.rs:978-993`) | yes, with the reuse point at the take, not at delivery's end |
| 5 | one deliverer, claimed under the lock when none is active, kept across finish and next take while a change is held | `Telling::claim` under the order lock (`face_plane.rs:368-373`), kept across the inner take loop (`face_plane.rs:328-331`); a thread that finds it held returns (`face_plane.rs:325-327`); the holder looks again after letting go (`face_plane.rs:324`) | yes; the drain is a look after the release, not a take before it (section 3.2) |
| 6 | the "already announced" mark is set at the take, in the lock section that fixes the listeners the change goes to | there is no mark: the take empties the slot (`engine/told.rs:207`); the core lock is let go of before any listener is read (`engine.rs:9042-9058`); `FacePlane::tell` reads the watchers' bound when it starts telling (`face_plane.rs:342`) and the hub's `fan` walks the live table a row at a time (`connectivity.rs:1173-1190`, `1284-1299`) | no |
| 7 | a delivery callback may take the session lock and returns | listeners are called with no engine lock held (`face_plane.rs:336-348`, `connectivity.rs:1170-1172`); a callback that steps the session hands out nothing itself (`engine/deliveries.rs:65`, `150`); the listener's own `gate` is held across its call (`connectivity.rs:821-840`) | yes |
| 8 | a history callback is called inside the lock and does not take it | the history is walked one row at a time, each row read under the core lock and called with none held (`connectivity.rs:462-473`, `1381-1399`); what arrives meanwhile waits in the listener's `Replay` rows and is reconciled against the engine's told notes (`connectivity.rs:807-816`, `849-878`, `engine/told.rs:224-250`) | no: the code is the on form of K3, the model is its off form, which DEC2 drops (R6) |
| 9 | no listener is released | `Connectivity::undeclare` (`connectivity.rs:1405-1409`) and `FacePlane::unwatch` (`face_plane.rs:260-266`) | no |

### 2.1 What each mismatch means for the model

- **1 (one lock).** The model's `Attempt`, `TakeFor` and `Finish` are cut along the core lock, but
  the code's claim and release of the hand-out are sections of the order lock alone, and its
  `owed` word is read with no lock (`plane_lock.rs:79-92`: a `Release` store under the lock, an
  `Acquire` load outside it). The lost wake-up argument of section 3.2 rests on that pair, which
  the model does not have. The listener table is a lock apart from the core lock, so "insert in the
  lock the history was read in" (`InsertInLock`) is not what the code does: the listener is put in
  the hub's table first, under the hub's lock alone (`connectivity.rs:1217-1243`), and its history
  read after, under the core lock a row at a time.
- **2 (one change a step).** Section 2.2. The model under-approximates: a step of several changes
  is a run of `Step`s with no interleaving and one `Attempt`, which the model reaches only while
  as many threads are idle as there are changes.
- **3 and 4 (slot freed at the take).** In the code a place may be attached again while its
  departure is being told. With one deliverer and the lowest number taken first, the arrival is
  taken only after the departure's last call returned, so `InOrder` should still hold; but the
  model's `SlotBound` counts changes undelivered, and with the slot freed at the take a place has
  its departure in flight and an arrival and a departure in its slots: three undelivered, two
  held. `SlotBound` as written is not the code's bound; the code's is "each slot holds one change",
  which the type gives (section 4, request R1).
- **6 (no mark, no snapshot).** The model's `SnapshotAtTake` is absent from the code, and
  `ConnEvents_without_snapshot_at_take.cfg` shows what that costs: `AtMostOnce`. Combined with 8,
  the code has two defects the model predicts (section 2.3).
- **8 (history outside the lock).** The model is of K3's off form, which is not implemented and
  which DEC2 drops: the on form is the one structure, and the model moves to it (R6). The code's
  on form reads the history from the faces that STAND (`engine/told.rs:255-277`, a face's facts),
  not from what was ANNOUNCED. The two differ by every change held untold.
- **9 (undeclare).** Section 3.4.

### 2.2 One change per engine step: where it does not hold

- **A group that ends or leaves.** `GroupFace::take_outcome` notes the departure of every member
  that stands, in one pass under the core lock (`engine/group.rs:1488-1512`).
- **A round of tasks.** Where links run as tasks (`wz_round`), one read runs every ready task in one
  hold of the core lock (`engine.rs:7046-7057`), so two faces lost, or one lost and one brought up,
  are reported in one step; a group's dispatch notes each arrival and loss of the iteration it is
  given (`engine/group.rs:2771-2797`).
- **A close.** `Core::end_links` ends every face in one step (`engine.rs:7061-7090`), but
  `end_faces` notes no departure (`wz-runtime-coop/src/faces.rs:3413-3434`) and the group members'
  departures it notes are never taken: a released session hands out nothing
  (`engine.rs:9049-9050`). A close tells a listener nothing, and neither does zenoh-pico's:
  `_z_session_close` (`src/session/utils.c:176-237`) marks the session closed, stops the runtime
  so the read task calls nothing more, clears both listener maps
  (`_z_connectivity_transport_listener_intmap_clear`, `_z_connectivity_link_listener_intmap_clear`)
  and waits for the callbacks under way (`_z_sync_group_wait`); no path of it reaches
  `_z_connectivity_peer_disconnected`, whose callers are a lease that expired, a failed transport,
  a Close received and a group's member lost (`transport/unicast/lease.c`, `unicast/read.c`,
  `multicast/lease.c`, `multicast/rx.c`). So a close is no difference: the listener's sequence
  ends at the close, and what was held untold is dropped with the listeners (R8).
- **The same place twice.** Since c0fa694eb3 the dial role dials again only once its departure is
  told, so a loss and a redial's arrival are no longer one step. An arrival and its departure in one
  step (a face brought up whose first turn ends its link, `engine.rs:6262-6265`) remain possible;
  the two slots hold them.

What it means: `Step` should take a nonempty set of changes at once, at most an arrival then its
departure at one place, numbered consecutively in one atomic step (section 4, request R2). Nothing
in the protocol depends on one change a step: the numbers order the changes and one deliverer tells
them; the property at risk is liveness under the model's fairness, which the larger step does not
weaken.

### 2.3 The defects the comparison finds

- **D1, an arrival told twice.** Thread A steps; a face comes up and its arrival is held untold.
  Before A takes it, thread B declares a listener with history: the history walks the faces that
  stand (`connectivity.rs:1386`), which include the new face, and tells it came; the replay ends and
  the listener goes live (`connectivity.rs:863-865`). A's hand-out then takes the arrival and `fan`
  hands it to the live listener (`connectivity.rs:807-816`): the same arrival twice. `AtMostOnce` is
  broken. The told notes do not help: the replay forgot them as it ended (`connectivity.rs:1397`).
- **D2, a departure told of a face never told came.** A face's loss is held untold and its facts go
  in the same step (`engine.rs:6058-6091`). A listener declared before the hand-out takes it walks
  the standing faces, which no longer include that face, and is not told it came; the hand-out then
  tells it the face went. The promise owes the listener the attach in its history (the face was
  attached as the announced changes stood) and then the detach; `InOrder` is broken.
- **D3, a history that is no snapshot.** `rows` takes the core lock for each row and lets it go
  between rows (`connectivity.rs:462-473`), so a change taken between two rows is half in the
  history; the told notes and the `Replay` rows reconcile it only while the queue has room. Past
  `MAX_CONNECTIVITY_REPLAY_EVENTS` the listener is converged to the standing faces, and "a row that
  went and came back under its key is told neither" (`connectivity.rs:1103-1107`): a lost
  reconnect, against the ruling's "lose and merge none".
- **D4, an undeclare from a listener's own callback (to be confirmed by a test).** `Delivery::call`
  holds the listener's `gate` across the C call (`connectivity.rs:823-836`), and an undeclare takes
  the same `gate` (`Delivery::retire`, `connectivity.rs:882-887`), a non-recursive kernel mutex
  (`wz-platform/src/os.rs:267-271`). A callback that undeclares its own listener would wait on
  itself. No test of the module undeclares from inside a call.

D1 and D2 need two threads (the read task and a thread that declares) and a change held untold
while the listener declares, which is the window between a step and its hand-out. Neither is an
artifact of the model: each is the trace `ConnEvents_without_snapshot_at_take.cfg` or
`ConnEvents_without_replay_in_lock.cfg` describes, with the code's history in place of the
model's.

## 3. The four parts the ruling left open

### DEC2: the decisions of 2026-11-28 (owner-delegated to main)

- **(c) Every place held: refuse, wait only for one's own.** An accepted link or a group member that
  comes when every place of its pool is held, by a face or by a departure not yet told, is
  REFUSED; only the dial role waits, and only for its own place. No place is reserved for untold
  departures beyond `max_faces` (`MAX_GROUP_MEMBERS` for a group): a reserve would be memory
  that no limit fixed at the open names. A refusal made because a place is held by an untold
  departure is counted apart from one made because faces stand, so a slow callback shows in the
  stats. Section 3.3 is the design.
- **K3: one structure, the on form, an explicit exception in every preset.** After design (a)
  (section 3.1) the on and the off form differ only in where a history callback runs: the off form
  calls it under the engine's lock, as zenoh-pico calls it under its peer lock
  (`src/api/connectivity.c` @ `_z_connectivity_replay_transport_history`), so a history
  callback that reads the connection list (`z_info_transports`, `z_info_links`) or otherwise
  calls into the session waits on itself; the on form calls it with no lock held. That is the same
  reason `feat-conn-scout.md` gives for K3. It is taken as an exception to the zenoh-pico
  preset's parity and is not a switch: one form in every preset, no
  `connectivity-unlocked-replay` capability, no `CONFIG_WZ_CAP_CONNECTIVITY_UNLOCKED_REPLAY`,
  and the off form is dropped from the code's plans and from the model's scope (R6). What a
  listener is handed is unchanged by it: under section 3.1 the history is the announced state at
  the listener's `since` and runs inside the declare, before it returns, then every change after,
  which is the sequence zenoh-pico's listener sees; a program that does not call back into the
  session from a history callback cannot tell the two apart.

Each part is designed on the ruling's principles (nothing lost, each change told once, memory fixed
at the open) and on one fact the code already keeps: the hand-out takes the changes out in the order
of their numbers, one caller at a time (I1, `face_plane.rs:315-334`). So "the changes taken so
far" is always a prefix of the numbers, and the stamp of the last one taken names a point of the
promise's sequence of announcements. Every design below hangs on that point.

### 3.1 (a) A listener registered while a change is being told

**The announced state of a place, read from what the place already holds.** A place has been
announced as standing, as a row, exactly in these cases, with nothing added to the place:

| what the place holds untold | announced state |
|---|---|
| a departure only, of row `r` | standing, as `r` |
| a departure before an arrival (its old face went, a new one came) | standing, as the departure's row |
| an arrival before a departure (a face came and went, neither taken) | absent |
| an arrival only | absent |
| nothing | standing as its facts' row when the face stands, absent otherwise |

A group's member row reads the same way, a member's row made by `MemberEvents::row_of`
(`engine/group.rs:519-524`). Under I2 these five are every state a place can be in.

**The protocol.**
1. The plane's order keeps `last_taken`, the stamp of the last change taken out, written in the take
   under the core lock (`engine/told.rs:181-219`). Each listener row keeps `since`, the
   `last_taken` of its registration.
2. Registration is one span of the core lock: `since := last_taken`, the listener put in the hub's
   table with it (the hub's lock taken inside the core lock; no path takes them the other way:
   `fan` and `next_listener` take the hub's lock with no engine lock held,
   `connectivity.rs:1173-1190`).
3. The history is the announced state of every place, in the order of the places, walked in the
   form DEC2 keeps: the span of step 2 also counts a history in progress in the order
   (`histories += 1`); the walk reads one place at a time under the core lock and calls with none
   held, so a history callback may call into the session; at its end `histories -= 1` under the
   order lock, then the registering thread hands out (`FacePlane::hand_out`). While
   `histories > 0` the take answers "paused" and takes nothing, so the announced state the walk
   reads cannot move under it. Arrivals and departures go on being held untold meanwhile; the steps
   are not stopped, only the hand-out. The walk runs inside the declare, which returns after it, as
   zenoh-pico's replay runs before its declare returns.
4. The hand-out tells change `n` to a listener only when `n > since`: `fan` skips a row whose
   `since` is not below the change's stamp, which the take hands out with the row.

**The invariant.** For every listener `l` and change `n`: `l` is handed `n` by the hand-out
exactly when `n > since(l)` and `l` is in the table when `n` is told; and `l`'s history is the
announced state after the changes up to `since(l)`, which is the promise's `ReplayOf(from[l])` with
`from[l]` the count of those changes. A registration from inside a watcher's call (the hand-out
held by its own thread) is covered: its `since` is the stamp of the change being told, which the
rest of that `fan` then skips, and the pause holds the outer hand-out's next take until the history
ended.

**The code change.**
- `face_plane::Order`: `last_taken: u64` and `histories: u32`; `FacePlane::begin_history` and
  `end_history` (the second hands out); the take's answer gains "paused", which does not settle
  the plane (`engine.rs:9054-9056`).
- `face_plane::Untold::announced` (the table above), and `Core::announced_at(cursor)` over the face
  places then the member rows, beside `face_link_at` (`engine/told.rs:255-277`), which the
  history no longer reads.
- `connectivity::ListenerRow` gains `since`; `Connectivity::declare` becomes the span of step 2
  and the walk of step 3; `fan` filters by `since`.
- What goes: the `Replay` rows of every listener (`MAX_CONNECTIVITY_REPLAY_EVENTS`), `finish_replay`,
  `converge`, `ListenerRow::replaying` and `end_replay`; the engine's told notes (`FaceTold`,
  tombs, the departed places kept for a tomb, `face_went`'s second place, `tell_came`,
  `tell_went`, `first_told_gone`, `forget_told` on `SessionEngine` and the port's `ToldLedger`).
  Memory: one `u64` a listener row and a `u64` and a count in the order, against a queue of
  `MAX_CONNECTIVITY_REPLAY_EVENTS` rows a listener and the told bits and tombs of every face. To be
  measured in `pico-api-coop-nostd` before it is called a gain.
- Tests: D1 and D2 as two-thread tests with the read task held between its step and its hand-out
  (red today, green after); a registration from inside a watcher's call is not handed the change
  being told and is handed the next; a history of a place in each of the five states.

### 3.2 (b) Looking again before giving up the hand-out

The code already does this, in a shape other than the model's: the holder takes until the take finds
nothing, lets go of the hand-out, and looks at `owed` again (`face_plane.rs:322-334`); a caller
that finds the hand-out held returns at once (`face_plane.rs:325-327`). The model's
`DrainBeforeLeave` takes the next change before it lets go.

**The protocol and why no change is left behind.**
1. A change is stamped, and `owed` set, under the order lock inside the core lock
   (`face_plane.rs:276-294`).
2. `owed` is cleared only in the core-lock span of a take that found nothing
   (`engine.rs:9048-9056`), so a change stamped before the clear is found by that take, and one
   stamped after sets `owed` again.
3. The holder lets go under the order lock (`face_plane.rs:376-380`) and then loads `owed`
   (`Acquire`, `plane_lock.rs:91-92`). A thread whose claim failed stamped its change in an
   order-lock section before its failed claim, which came before the holder's release; the release
   orders the holder's later load after the stamp, so the holder sees `owed` and claims again.
4. With 3.1, a take that answers "paused" leaves `owed` set and the hand-out is let go; the history
   that paused it hands out as it ends, so the same argument covers it.

**The invariant.** Never `owed` with no caller holding the hand-out and none about to look again:
`owed => telling \/ some thread is between its release and its look \/ histories > 0`.

**The code change.** None for the shape; the "paused" answer of 3.1 and its test (a change held
while a history runs is told when the history ends, with no step after it). The existing test
`one_hand_out_tells_at_a_time_and_tells_what_was_held_meanwhile` holds step 3.

### 3.3 (c) Every place held: refuse, or wait

Under I2 a place whose departure is untold is not given to a face that comes, so a slow callback can
hold every place. What the code does today, by kind of place:
- an accepted link: refused at admission when the table is full of faces and untold departures
  (`faces_full` and `give_up_a_departure`, `engine/told.rs:459-472`);
- the dial role: waits in `Departing` for its own place (`link_life.rs:575-581`), a place no
  other face takes;
- a group member: turned away at admission, the rows holding an untold change counted as held
  (`engine/group.rs:236-254`).

**Decided (DEC2): refuse at every admission to a shared pool, wait only for a place that is the
waiter's own.** Reasons:
1. The engine is sans-I/O (P2 of `docs/c-abi-architecture.md`): a step cannot wait for a
   callback, and a callback may step the session, so a wait inside a step is a cycle.
2. Refusal is the answer P3 gives to a full pool, at the call that asks, never a growth.
3. Every refused party retries by its protocol: a peer dials again, a group member's JOIN comes each
   period, so nothing is lost but time, and the place comes back once the hand-out tells the
   departure, which the hand-out after every step does.
4. A full listener is refused the same way past `Z_LISTEN_MAX_CONNECTION_NB` in the zenoh-pico
   preset (`feat-conn-scout.md`, section 8, the stated cost of I2).
5. The dial role's wait is for its own place, which no other face can take, and ends when its own
   departure is taken out; it holds nothing another party needs.

The code change: count the refusals made because a place holds an untold departure apart from those
made because faces stand (`FacePlane`'s counters beside `coalesced`, which can go once a test shows
it stays zero under I2), so a slow callback is visible in the stats. The admission itself already
does what DEC2 decided: an accepted link is refused (`faces_full`, `give_up_a_departure`), a group
member turned away (`admits_another` over the members that stand and `rows_held`), the dial role
waits in `Departing`, and no place beyond `max_faces` is reserved. Tests of the counters: a link
refused while every place holds an untold departure counts one held refusal and no full one, and
one refused while faces stand counts the reverse (red if the two share a counter); the same for a
group member turned away.

**The invariant.** Each slot holds at most one change (by the type), and an admission is refused
for want of a place only when every place is held by a face or an untold departure.

### 3.4 (d) A listener undeclared while a change is being told

**The protocol.**
1. Undeclare takes the listener's row out of the hub's table under the hub's lock
   (`connectivity.rs:1194-1198`): no `fan` reaches it after.
2. A call of the listener running on another thread is waited for, through the listener's `gate`,
   then its closure is taken out and dropped (`connectivity.rs:882-887`): undeclare returns after
   the last call returned and the drop ran (P11).
3. A call running on the undeclaring thread itself (an undeclare from the listener's own callback)
   is not waited for: the delivery keeps the word of the thread calling it (`os::current_word`)
   while a call runs; `retire` from that thread marks the closure retired and returns, and the
   call path drops the closure as the call returns, outside the `gate`. This removes D4.

**The invariant.** After undeclare returns, the listener is called no more (`NothingAfterGone`);
what it was handed is a prefix of what it was owed, with no gap; its closure is dropped once. A row
given to a new listener starts at the new listener's `since` (3.1), so a reused row carries nothing
of the old.

**The code change.** `Delivery`: an atomic `calling` (the caller's thread word, zero for none) and a
`retired` flag; `call` sets and clears `calling` inside the `gate` and drops a retired closure
after it; `retire` reads `calling` first. Tests: a callback that undeclares its own listener
returns, is called no more, and its drop runs once (red today: it waits on itself); an undeclare
from another thread during a slow call returns after that call.

## 4. The request to the formal track (R1 to R8), after DEC2, against `IndInv`

One request, for the formal track's model of the connection events (`docs/formal/conn-events/` as
25c40fbc26 holds it: `ConnEvents.tla` with its inductive invariant `IndInv` and its types
`TypeOK`, `ConnEventsService.tla`, their configurations and `models.json`). Each item is a change of
the model; its outcome is run with TLC and with Apalache and declared in `conn-events/models.json`
under the judge's rules (SCE `sce-build/src/formal/models.rs` and `inductive.rs`, `declared`, at
3fbffb5110d): every invariant and property a holding run checks has a run that shows it fail;
every part has a run that takes it out and says whether the promise is broken or kept (and why,
when kept); each stated progress has a run where it fails; no run that checks a temporal property
has a `CONSTRAINT`; every holding run records its distinct states; every theorem `IndInv` implies
is checked by a holding TLC run; and `IndInv` has a holding inductive run at each size and, for
each part it rests on, a run that takes the part out and names the obligation that fails, the
ones before it holding. What each item expects is what this side reads from the code and the
designs of section 3; where TLC or Apalache answers otherwise, the answer is the finding, and it
comes back to this file.

**What the copy is a model of.** The copy still holds the assumptions written before section 2
compared them with the code: one lock (1), one change per engine step (2), a slot freed when its
delivery ends (3, 4), an "already announced" mark and a listener snapshot fixed at the take (6),
the history read and called inside the lock that inserts the listener (8), no undeclare (9).
`IndInv` is proved of that model, not of the code; R1 to R8 replace those assumptions, and what
this request asks to be proved is the model after them. Each item says which conjuncts of
`IndInv` it changes or adds, and what base, step and implies must still show after it; the
proof stays one at fixed sizes, for every length of execution, at least the three of today
(places, listeners, threads, changes 2/2/2/3, 2/2/2/4, 3/3/3/6), with R4's places in place of
today's.

**`IndInv` today, by conjunct.** The module names none; the names here are this request's:
- I-types: the values the steps keep in their sets.
- I-order: changes announced in the order of their numbers, none before it is made.
- I-one: at most one thread delivers, and its change is the last announced; a thread that does not
  deliver holds no change and no listeners.
- I-ended: every change announced has ended its delivery but the one being delivered.
- I-slots: the slots hold exactly the changes whose delivery has not ended, each in its place's
  slot of its kind.
- I-last: a place is up exactly when its last change is an attach, and a detach not delivered is
  the last change of its place.
- I-told: each place's already announced change is its last announced one.
- I-table: a listener is in the table once it registered, at a point among the announced changes,
  and a deliverer calls exactly the listeners registered before its change was announced.
- I-handed: what a listener was handed is its history, then the changes delivered to it after,
  in the order of their numbers.

It implies `SlotBound`, `InOrder`, `AtMostOnce` and `AnnouncedByNumber`, and rests on seven parts,
each of which breaks the step when taken out: `TwoSlots`, `HoldUntilDelivered`, `SeqOrder`,
`OneDeliverer`, `ReplayInLock`, `InsertInLock`, `SnapshotAtTake`. `CallOutsideLock` and
`DrainBeforeLeave` are not among them: what they keep is progress.

**Scope.** The model is of the one structure DEC2 keeps: the history is read under the lock a place
at a time and called with no lock held, the hand-out paused while it runs (section 3.1). K3's off
form (history read and called inside the lock that inserts the listener) is out of the model's
scope: `ReplayInLock` and its runs go, and the README's assumption 8 and its "Left open" item on
the history are restated for the on form. Assumption 7 (a delivery callback may take the session
lock and returns) now holds of a history callback too.

- **R1, the slot freed at the take.** `TakeFor` empties the change's slot; `Finish` frees
  nothing. `HoldUntilDelivered` becomes `HoldUntilTaken`: an attach at a place is not admitted
  while its detach slot holds a change not taken. Restate `SlotBound` as the code's bound, no
  change written over one not taken (every change made and not taken is the one its slot holds),
  and add `InFlightBound`: at most three changes of one place undelivered (two held, one being
  told). *`IndInv`:* I-slots becomes "the slots hold exactly the changes made and not taken, the
  numbers above the count announced, each in its place's slot of its kind"; I-last's second half
  becomes "a detach not taken is the last change of its place"; I-ended stays, as the history of
  when a delivery ended. The step must still show that no slot is written over: an attach is
  admitted only with its place's detach slot empty (`HoldUntilTaken`), and its attach slot is
  then empty by I-slots and I-order (the place's last change is a detach, and a change not taken
  has every later one not taken). Implies gains `InFlightBound` (I-one's one change in flight
  and the two slots) and the restated `SlotBound`. Inductive runs that take out `TwoSlots` and
  `HoldUntilTaken` fail the step. Expected of TLC: `InOrder` and `AtMostOnce` hold; without
  `HoldUntilTaken`, `SlotBound` fails (and `InFlightBound` in a run of its own, or it is dropped
  if no part breaks it apart from `SlotBound`).
- **R2, several changes a step.** `Step(t, S)` for a nonempty set `S` of changes (R4's arrivals
  and losses), at most an arrival then its departure at one place, numbered consecutively in one
  atomic step, `MaxChanges` bounding the total; a group's end (every member's departure in one
  step) is such a step. *`IndInv`:* no conjunct changes; the step obligation does. From a state
  that satisfies `IndInv`, a step that makes several changes must end in one that does: the new
  numbers follow `Len(made)` with none announced (I-order, I-one, I-ended untouched), each change
  lands in an empty slot of its own (I-slots, the arrival admitted by `HoldUntilTaken` and its
  departure in the detach slot that admission found empty), and I-last holds after the last of
  them. Expected: nothing changes in what holds or in which parts break the step; the state
  count grows.
- **R3, the hand-out as the code lets go of it.** An `owed` flag set by `Step` and cleared by a
  take that finds nothing; `Finish` with nothing left lets go of the role; a thread whose
  `Attempt` finds the role held goes idle; the holder, after letting go, `Recheck`s `owed` and
  claims again. `LookAfterRelease` replaces `DrainBeforeLeave`; without it, `Delivered` fails and
  `Quiet` is lost, promise kept, as the current part's runs say. *`IndInv`:* I-types and I-one
  gain the phase between a release and its look (a thread there holds no change); a new conjunct,
  stated also as an invariant `NoLostWakeUp` that the holding runs check and `IndInv` implies:
  while a slot holds a change `owed` is set, and `owed` is set only while a thread delivers, a
  thread is between its release and its look, a thread is about to attempt, or a history is under
  way (R6), which is section 3.2's invariant. Its first half is section 3.2's steps 1 and 2 (stamp
  and clear under the lock), its second step 3 (look after the release). The step must show it of
  every action that clears `owed` or lets go of the role; an inductive run without
  `LookAfterRelease` fails the step. This makes the safety half of `Delivered` (no change left
  with no thread to hand it out) a proof for every length; `Delivered` and `Quiet` stay TLC's, at
  its sizes.
- **R4, every place held: refuse, or wait for one's own (DEC2 (c)).** The places are the
  constants and nothing more: a pool (`Pool`, the accepted links' `max_faces` places, which also
  stands for a group's member rows, whose rule is the same) and the dial role's own place
  (`DialPlace`); no action makes a place, so no place is reserved beyond them. An arrival to the
  pool (`Arrive`) is answered in the step it comes: it takes a free place (no face, no detach not
  taken), or, with none free, is REFUSED, a step that changes no place and hands no listener
  anything, its cause `held` when some place of the pool holds a detach not taken and `full`
  otherwise; it never waits. The dial role's arrival (`Redial`) is enabled only while its own
  place's detach slot is empty: it waits, and no other arrival takes that place. The refusals are
  recorded as a history variable of the last one (`lastRefusal`: its cause, and the pool's free
  and held places at it), not as counters, so the state space stays finite and the step is the
  same at every count; the code's two counters are what that record stands for. New checks:
  `RefusedOnlyWhenHeld` (a refusal recorded `held` had no place of the pool free and at least one
  holding a detach not taken) and the progress `DialReturns` (a dial role waiting for its place is
  attached in the end, under the deliverers' fairness and the dial's own). New part `CountApart`
  (each refusal recorded by its cause): without it every refusal is recorded `held`, and
  `RefusedOnlyWhenHeld` fails when the pool is full of faces; promise kept, since a counter tells a
  listener nothing (it is what shows a slow callback in the stats). `DialReturns` fails without
  the deliverers' fairness (a run checking that one property, as
  `ConnEvents_live_without_fairness.cfg` does for `Delivered`). *`IndInv`:* I-types gains the
  record and the places become `Pool` and `DialPlace`; a new conjunct is `RefusedOnlyWhenHeld`
  itself, true of the record the refusing step writes; I-last's second half (R1's form) is what
  makes a place free for `Arrive` and what `Redial` waits on, so the step shows for both that no
  slot is written over. A refusal changes no place, slot, table or listener, so the step keeps
  every other conjunct by being no change of them. Implies gains `RefusedOnlyWhenHeld`; an
  inductive run without `CountApart` fails the step. Bounds: the pool of two places and the
  dial's one, or the pool of one where the state count asks for it (`RefusedOnlyWhenHeld` says
  something only with a pool of two); the wider size a pool of three and the dial's place.
- **R5, undeclare.** `Undeclare(l)` takes `l` out of the table (`gone[l]`), then waits until no
  other thread is calling `l`; `CallAndUndeclare(t, l)` is an undeclare from `l`'s own call,
  which marks `l` retired and returns, the call dropping the closure as it returns (section 3.4).
  A call is then two steps, its start and its return (`calling[t]`), so that there is a call to
  wait for. In the promise, an undeclared listener's `received` is a prefix of what it is owed and
  grows no more (`NothingAfterGone`), and `Delivered` is owed only to listeners not gone. Parts:
  `WaitForCall` (without it an undeclare returns while another thread's call is under way, and
  that call is handed to the listener after: `NothingAfterGone`, promise broken) and
  `RetireOwnCall` (without it an undeclare from the listener's own call waits on itself:
  `Delivered` fails, promise kept, since nothing false is handed out; this is D4). *`IndInv`:*
  I-table becomes "in the table exactly while registered and not gone"; I-one gains `calling` (a
  thread in a call is a deliverer, calling a listener `Callable` gave it);
  I-handed for a gone listener stops at what it held when its undeclare returned (a history
  variable of that length); a new conjunct, the state form of `NothingAfterGone`: no thread but
  the listener's own, in a retired call, is calling a listener whose undeclare returned, and its
  `received` is the one recorded then. Implies gains `NothingAfterGone`; an inductive run without
  `WaitForCall` fails the step. `RetireOwnCall` is not one `IndInv` rests on: what it keeps is
  progress, TLC's.
- **R6, registration in the one form DEC2 keeps (section 3.1).** `lastTaken` in the order and
  `since[l]` a listener; the listeners a change goes to are the table as it stands at each call,
  filtered by `since[l] < cur[t]` (`Callable(t)`), in place of the snapshot at the take.
  `RegisterBegin(t, l)`, one atomic step: `since[l] := lastTaken`, `from[l]` the count of
  changes announced so far, `l` put in the table, `histories := histories + 1`; it is enabled for
  a thread that is idle and for one inside a call (a registration from a callback, section 3.1).
  `HistoryCall(t, l, p)`, one place a step, with no lock held: `l` handed the attach of `p` when
  `p`'s announced state (section 3.1's table) is standing. `RegisterEnd(t, l)`:
  `histories := histories - 1`, then the registering thread attempts the hand-out. `TakeFor` and
  the take in `Finish` are enabled only while `histories = 0`. Parts, replacing `ReplayInLock`,
  `InsertInLock` and `SnapshotAtTake`: `PauseForHistory` (without it a change taken during the
  walk is in the history and handed again: `AtMostOnce`, broken), `SinceFilter` (without it the
  change being told when `l` registered, already in `l`'s history, reaches `l` again from the
  live table: `AtMostOnce`, broken) and `RegisterInOneSpan` (`since`, the insert and the pause in
  one step; without it a change taken between the read of `since` and the insert is owed to `l`
  and reaches it neither by the hand-out nor as itself in the history: the run declares what TLC
  finds, `InOrder`, `Delivered` or `Refines`). `CallOutsideLock` stays and covers the history
  calls: without it a history or a delivery callback that reads the faces waits on itself:
  `Delivered`, promise kept. *`IndInv`:* I-table's snapshot clause goes with `SnapshotAtTake`
  and `snap`. In its place: `lastTaken` is the count announced (with I-order, the stamp of the
  last change taken names it); `since[l] = from[l]` for every registered listener; `histories`
  is the number of listeners between their `RegisterBegin` and `RegisterEnd`, and while one is,
  nothing has been announced since it began (`Len(announcements) = from[l]`) and nothing has
  been delivered to it (the change in flight at its registration is not above its `since`).
  I-handed changes its order: the history is handed a place at a time in the order of the
  places, not of the numbers, so what a listener was handed is the attaches of the places its
  walk has passed, as the announced state stood at `from[l]`, then the changes delivered to it
  after, in the order of their numbers. The step must show all of this of a registration from
  inside a call too. Implies keeps its theorems; `AnnouncedByNumber` holds as before. Inductive
  runs without `PauseForHistory`, `SinceFilter` and `RegisterInOneSpan` each fail the step,
  replacing the three runs of the parts they replace. `Refines` stays TLC's: the mapping is to
  read a listener between its two registration steps as not yet registered, so `RegisterEnd` is
  the promise's registration (the pause is what keeps the count announced at it equal to
  `since`), or the promise is to hand a history a place at a time; which one is the formal
  track's choice.
- **R7, the history's source.** A part `HistoryOfAnnounced`, whose removal reads a place's history
  from the changes made, not those announced (the code's `face_link_at` today). Expected without
  it, one run each: `AtMostOnce` (D1, an arrival held untold in the history and then handed out)
  and `InOrder` (D2, the detach of a face whose attach the history left out). This pins the
  defect class of section 2.3 to two runs, which go red on the code's shape and green on 3.1's.
  *`IndInv`:* the code keeps no "already announced" mark (assumption 6), so `HistoryCall` reads
  a place's announced state from what its slots hold and whether it is up, by section 3.1's five
  rows, and `told` becomes a history variable read only by the proof. A new conjunct says the
  two agree: for every place, the announced state read from its slots and `Up(p)` is standing
  exactly when `told[p]` is an attach. It rests on R1's I-slots, I-last and I-order, and it is
  what makes section 3.1's table a fact for every length of execution, not only at TLC's bounds.
  An inductive run without `HistoryOfAnnounced` fails the step (I-handed, at a `HistoryCall`).
- **R8, a close.** zenoh-pico's close tells its listeners nothing and drops them after the callbacks
  under way return (section 2.2, `src/session/utils.c:176-237`); wz's close does the same. Model
  it as `Close`, a step after which no step and no call happens: every listener is gone, what was
  held untold is dropped, and the promise ends there. `Delivered` and `DialReturns` are owed only
  to behaviours that do not close; `NothingAfterGone` covers every listener after the close. No
  part: a close that told the departures held would be a difference from zenoh-pico, not a
  mechanism of this protocol. `Close` is enabled only while no call is under way, which stands
  for zenoh-pico's wait for the callbacks under way (`_z_sync_group_wait`); a close from inside a
  callback is not modelled. It empties the slots and ends the deliverer's role, so `Quiet` holds
  after it and stays possible. *`IndInv`:* a new conjunct: once closed, every listener is gone
  with what it held recorded (R5), no thread delivers, attempts or calls, and the slots are
  empty; every other action is enabled only while not closed. The step must show that `Close`
  lands in a state that satisfies `IndInv`, I-handed of each listener frozen at what it held;
  after it there is no step to show.

**The parts after the request.** `TwoSlots`, `HoldUntilTaken`, `SeqOrder`, `OneDeliverer`,
`LookAfterRelease`, `CallOutsideLock`, `PauseForHistory`, `SinceFilter`, `RegisterInOneSpan`,
`HistoryOfAnnounced`, `CountApart`, `WaitForCall`, `RetireOwnCall`. Gone: `ReplayInLock` (out of
scope with the off form), `InsertInLock` (into `RegisterInOneSpan`), `SnapshotAtTake` (replaced by
`SinceFilter`), `DrainBeforeLeave` and `HoldUntilDelivered` (renamed with their new meaning). The
checks: `InOrder`, `AtMostOnce`, `NothingAfterGone` and `Refines` of the promise; `SlotBound`,
`InFlightBound`, `RefusedOnlyWhenHeld`, `NoLostWakeUp` and `AnnouncedByNumber` of the protocol;
progress `Delivered` and `DialReturns`; `Quiet` always possible. The holding runs' bounds stay
those of today where the state count allows (two pool places and the dial's, two listeners, two
threads, three changes; four for the `HoldUntilTaken` run), and each holding run records its
count.

**The inductive invariant after the request.** `IndInv` implies `SlotBound`, `InFlightBound`,
`InOrder`, `AtMostOnce`, `AnnouncedByNumber`, `NothingAfterGone`, `RefusedOnlyWhenHeld` and
`NoLostWakeUp`, and holds for base, step and implies at each size of its holding runs. It rests on
eleven parts, each with an inductive run that takes it out and fails the step: `TwoSlots`,
`HoldUntilTaken`, `SeqOrder`, `OneDeliverer`, `PauseForHistory`, `SinceFilter`,
`RegisterInOneSpan`, `HistoryOfAnnounced`, `WaitForCall`, `CountApart` and `LookAfterRelease`.
`CallOutsideLock` and `RetireOwnCall` keep progress only, and no inductive run takes them out.
Where the step holds without one of the eleven, or fails without a part this list leaves out,
that is a finding, and it comes back to this file. `Delivered`, `DialReturns`, `Quiet` and
`Refines` stay bounded, TLC's.

### 4.1 The run of R1 to R8, read against the engine

The formal track applied R1 to R8 and ran every run of its manifest by hand, outside the judge
(`docs/formal/conn-events/`, with its revision that makes the dial role's reserve a parameter of a
run; its README has each run's answer). The code cited here is this lane's base, 9a858b26e4, where
sections 3.1 to 3.4 are in the code.

**What came back.**
- TLC, 26 runs, each as declared. The four holding runs hold: `ConnEvents.cfg` (3,337,596 distinct
  states), `ConnEvents_four_changes.cfg` (5,169,983), `ConnEvents_live.cfg` (616,049) and
  `ConnEvents_live_open.cfg` (613,115), and in the two live runs `Quiet` stays possible from every
  state (AG EF). Each of the twenty runs that take a part or a fairness out breaks what it
  declares, so every invariant and property a holding run checks has a run that breaks it, as
  section 4 asks; the two witness runs reach the states departure 5 below names.
- What section 4 left to TLC's answer: without `RegisterInOneSpan` it finds `InOrder` (R6); without
  `HoldUntilTaken`, `SlotBound` at four changes and `InFlightBound` in a run of its own at four, so
  `InFlightBound` stays (R1); without `LookAfterRelease`, `Delivered`, `NoLostWakeUp` and `Quiet`
  (R3); without `CountApart`, `RefusedOnlyWhenHeld` (R4); without `WaitForCall`, `NothingAfterGone`,
  and without `RetireOwnCall`, `Delivered` (R5, D4); without `HistoryOfAnnounced`, `AtMostOnce` (D1)
  and `InOrder` (D2) (R7); with the dial role's fairness alone, `DialReturns` (R4).
- Apalache 0.63.0: `IndInv` holds for base, step and implies at the base size (a pool of two places
  and the dial's, two listeners, two threads, three changes) and at the four-change size (a pool of
  one place and the dial's, four changes, a session never closed, the pool R4 allows where the state
  count asks for it). At the wider size (a pool of three places and the dial's, three listeners,
  three threads, six changes) the base holds and the step and implies are in progress: until they
  answer, the proof for every length of execution stands at the first two sizes. The step was run
  again with `DialReserve` and holds at both; base and implies read no `Fits`, so theirs stand.
  Each of the eleven parts section 4 names breaks the step with the base holding, and
  `CallOutsideLock` and `RetireOwnCall` keep progress only. No finding against section 4's list
  comes back.

**Where the model departs from section 4, and the engine.** The model's README names five
departures. Each is the engine's shape and is taken here:

1. **`UndeclareFair` in `LiveSpec`.** R5 makes an undeclare two steps, out of the table and its
   return, and asked fairness of the deliverers and the dial role alone. A call whose listener
   undeclared itself returns only once that undeclare returned, and the return is no thread's step,
   so `DialReturns` failed on a behaviour in which it never returns. The model adds weak fairness of
   each undeclare's return. In the engine an undeclare is a call the program's thread runs to its
   end: it takes the listener off the hub (`Connectivity::undeclare` and `take`,
   `connectivity.rs:1190-1194`, `987-991`), then `Delivery::retire` (`connectivity.rs:740-747`)
   returns at once on the thread whose call it is made from, and on any other waits on the
   listener's `gate`, which a call holds only while it runs (`Delivery::call`, `704-728`). Off the
   table, no later call reaches the listener (`next_listener`, `connectivity.rs:965-983`), so the
   wait is for calls already under way, and an undeclare able to return stays able until it does:
   weak fairness is that thread's own progress, as the deliverers' is.
2. **`Closes`, a parameter of a run, between R3 and R8.** R3 asked that `Quiet` be lost without
   `LookAfterRelease`, and R8 that a close empty the slots so that `Quiet` holds after it. In one
   run a close reaches `Quiet` from every state with no call under way, so R3's run could not fail.
   The runs with `Closes = FALSE` check that `Quiet` stays possible by the hand-out alone
   (`ConnEvents_live_open.cfg` holds it, `ConnEvents_possible_without_look_after_release.cfg` loses
   it); those with `Closes = TRUE` keep the close. In the engine a close is the program's call
   (`z_close`, `wz-capi-pico/src/session.rs:3270-3286`, into `SessionDrive::close`,
   `engine.rs:13442-13467`), never a step the engine takes itself: once the session is released the
   take finds nothing (`engine.rs:9116-9122`), which clears `owed` (`face_plane.rs:326-329`), the
   history reads nothing (`engine.rs:12273-12275`), and the listeners go with `close_listeners`
   (`wz-capi-pico/src/session_ext.rs:219-222`, `connectivity.rs:1197-1201`), `z_close` waiting for
   the callbacks under way. So D9's `Quiet` is a promise of a session the program does not close,
   which `Closes = FALSE` checks, and R8's close is what `Closes = TRUE` checks.
3. **An undeclare from its own callback, in two steps.** R5's `CallAndUndeclare` marked the listener
   retired and returned in one step. The model's takes the listener out of the table, hands it the
   change its call carries and marks the call its own; the undeclare then returns through
   `UndeclareEnd`, the step an undeclare from another thread ends with too, and the call returns
   after it, dropping the closure (`Return`). The engine has the same three: `undeclare` takes the
   entry off the hub under the hub's lock (`connectivity.rs:1190-1194`, `987-991`), `retire` reads
   its own thread's word in `calling` and marks the delivery retired (`connectivity.rs:740-742`),
   and the call, once the callback returns, takes the closure out and drops it with the gate let go
   (`connectivity.rs:722-728`). Without `RetireOwnCall` the return waits on the own call too and
   `Delivered` fails, which is D4; `a_callback_that_undeclares_its_own_listener_returns`
   (`connectivity.rs:2778`) is that trace on the code.
4. **A run that breaks `AnnouncedByNumber`** (`ConnEvents_without_seq_order_announced.cfg`). The
   copy at 25c40fbc26 checked it in its holding runs with no run that broke it, which the judge's
   rule of section 4 refuses; without `SeqOrder` it now fails. The engine's `since` stands on that
   fact: the take takes the change of the lowest stamp (`take_first_untold`,
   `engine/told.rs:53-76`), the plane counts a take as every stamp below it taken (`Order::taken`,
   `face_plane.rs:171-173`, `328`), a history begins at that count (`begin_history`,
   `face_plane.rs:345-350`), and the hub keeps it as the listener's `since` (`admit`,
   `connectivity.rs:1009-1031`) and tells a change only at or past it (`connectivity.rs:975`). Taken
   out of order, that count would name as taken a change still held, which a listener registered
   then would have neither in its history nor from the hand-out. The code's stamps start at 0 and
   the model's numbers at 1, so the code's `since`, the count taken, is the model's `lastTaken`, and
   its `since <= stamp` is the model's `since < n`.

5. **The change kept at the bound for the dial role's return (`Fits`): resolved.** The copy at
   0fbcc9a1f3 kept it in every run: a change that left the dial role's place without a face kept
   one change of `MaxChanges` for the role's return, so that the bound never stood between the role
   and its place and `DialReturns` said something at the bound. It narrowed what the pool could do
   while the dial role had no face: at the base size it left the pool two changes, so a pool place
   was never used again, though section 4 asks the base size to reach that. The engine has no such
   budget; the dial role waits only for its own place (`read_departure`, `link_life.rs:585-593`),
   whatever the pool does. The reserve is now a parameter of a run, `DialReserve`, on only where
   `DialReturns` needs it (`ConnEvents_live.cfg`, `ConnEvents_live_open.cfg`,
   `ConnEvents_dial_without_fairness.cfg`) and off in every other, `ConnEvents.cfg` among them.
   Two witness runs on `ConnEvents.cfg`'s constants show the base size reaches what the reserve hid:
   `ConnEvents_reaches_pool_reuse.cfg`, a pool place attached, detached and attached again, and
   `ConnEvents_reaches_mixed_refusal.cfg`, an arrival refused for a held place with one place held
   and the other with a face. A bound of the return's own beside `MaxChanges` was not taken: `made`
   would grow past `MaxChanges`, longer than `Gen(MaxChanges)` lets `TypeOK` give it, so
   `IndInv` would not range over the states it reaches.

**The parts in the engine**, at 9a858b26e4:

| Part | Where the engine has it |
|---|---|
| `TwoSlots` | `Untold`'s arrival and departure (`face_plane.rs:57-61`) |
| `HoldUntilTaken` | an arrival only in a place that holds nothing untold (`face_plane.rs:111-119`); a taken face's place kept while its departure is untold (`keep_departed`, `engine/told.rs:180-199`; `let_go_if_spent`, `202-207`); the dial role in `Departing` until its departure is told (`read_departure`, `link_life.rs:585-593`) |
| `SeqOrder` | the lowest stamp taken first (`take_first_untold`, `engine/told.rs:53-76`) |
| `OneDeliverer` | `Telling`, claimed and let go under the order lock (`face_plane.rs:410-428`) |
| `LookAfterRelease` | `hand_out`'s outer loop reads `owed` again after the hand-out is let go (`face_plane.rs:367-382`) |
| `CallOutsideLock` | each watcher and each listener called with no engine lock held (`face_plane.rs:389-396`, `connectivity.rs:960-983`); each history row read under the lock and called after it (`engine.rs:12270-12277`, `connectivity.rs:1163-1177`) |
| `PauseForHistory` | the take answers nothing while a history is read (`take_next`, `face_plane.rs:319-332`) |
| `SinceFilter` | `row.since <= change` (`next_listener`, `connectivity.rs:965-983`) |
| `RegisterInOneSpan` | the count read, the history counted and the listener put in the hub in one span of the core lock (`begin_face_history`, `engine.rs:12262-12265`; `declare`, `connectivity.rs:1158-1162`) |
| `HistoryOfAnnounced` | `Untold::announced` (`face_plane.rs:128-138`), read by `announced_face_link_at` (`engine/told.rs:121-151`) |
| `CountApart` | withdrawn: the counter had no reader outside its tests and no preset counts it, so it and the walk that fed it are gone; the refusal stays and is observed by its outcome, a face refused and the places unchanged while the places held for untold departures fill the table (`faces_full`, `engine/faces_added.rs`; `tests/listen.rs` `a_place_owing_a_departure_refuses_a_face_until_it_is_told`) |
| `WaitForCall`, `RetireOwnCall` | `Delivery::retire` (`connectivity.rs:734-747`) |

## 5. What is not settled here

- The measurements of 3.1's removal (the told notes and the replay rows), which this file does not
  claim.
- `IndInv`'s step and implies at the wider size, still running when section 4.1 was written.
- `feat-conn-scout.md` still describes K3 as a capability (its section 5 row and section 8's "K3's
  off form, recorded for the owner's ruling"); DEC2 makes it the one structure, an explicit
  exception, and that file's lane restates it.
