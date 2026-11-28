# Connection events: the formal model against the engine, and the parts the ruling left open

Status, 2026-11-28. The model is `docs/formal/conn-events/` (`ConnEventsService.tla`, the promise;
`ConnEvents.tla`, the protocol; one configuration per part; `models.json`), written and run by
hand by the formal track after the owner's second ruling on CN4
(`docs/c-abi-migration/feat-conn-scout.md`, section 8). This file holds two things the model's
README asks of wz: its assumptions about the engine, each read against the code at this branch's
base (8d1720b2cf), and a design for each of the four parts the ruling left open. It edits no
section of `feat-conn-scout.md`.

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
| 8 | a history callback is called inside the lock and does not take it | the history is walked one row at a time, each row read under the core lock and called with none held (`connectivity.rs:462-473`, `1381-1399`); what arrives meanwhile waits in the listener's `Replay` rows and is reconciled against the engine's told notes (`connectivity.rs:807-816`, `849-878`, `engine/told.rs:224-250`) | no: the code is the on form of K3, the model is its off form |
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
- **8 (history outside the lock).** The model is of K3's off form, which is not implemented
  (`feat-conn-scout.md`, section 8, "K3's off form, recorded for the owner's ruling"). The code's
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
  (`engine.rs:9049-9050`). A close tells a listener nothing; whether zenoh-pico tells its listeners
  the departures at its close is to be read in the pinned zenoh-pico source before this is called a
  difference.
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
  (`wz-capi-port/src/os.rs:267-271`). A callback that undeclares its own listener would wait on
  itself. No test of the module undeclares from inside a call.

D1 and D2 need two threads (the read task and a thread that declares) and a change held untold
while the listener declares, which is the window between a step and its hand-out. Neither is an
artifact of the model: each is the trace `ConnEvents_without_snapshot_at_take.cfg` or
`ConnEvents_without_replay_in_lock.cfg` describes, with the code's history in place of the
model's.

## 3. The four parts the ruling left open

Each is designed on the ruling's principles (nothing lost, each change told once, memory fixed at
the open) and on one fact the code already keeps: the hand-out takes the changes out in the order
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
3. The history is the announced state of every place, in the order of the places.
   - Off form (zenoh-pico's): walked and called inside that same span. A history callback that calls
     into the session waits on itself, as zenoh-pico's does.
   - On form (a callback may call into the session): the span also counts a history in progress in
     the order (`histories += 1`); the walk reads one place at a time under the core lock and calls
     with none held; at its end `histories -= 1` under the order lock, then the registering thread
     hands out (`FacePlane::hand_out`). While `histories > 0` the take answers "paused" and takes
     nothing, so the announced state the walk reads cannot move under it. Arrivals and departures
     go on being held untold meanwhile; the steps are not stopped, only the hand-out.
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

**Recommendation: refuse at every admission to a shared pool, wait only for a place that is the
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
it stays zero under I2), so a slow callback is visible in the stats. **Owner question**: confirm
"refuse" for accepted links and group members, with no places reserved for untold departures
beyond `max_faces`.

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

## 4. Requests for the model

Each is a change to `docs/formal/conn-events/ConnEvents.tla` (and its promise where named), to be
run by the formal track and its outcome declared in `conn-events/models.json`.

- **R1, the slot freed at the take.** `TakeFor` empties the change's slot; `Finish` frees nothing.
  `HoldUntilDelivered` keeps reading the detach slot (it becomes "until taken"; rename it
  `HoldUntilTaken`). Restate `SlotBound` as the code's bound, at most one change a slot, and add
  `InFlightBound`: at most three changes of one place undelivered (two held, one being told).
  Expected: `InOrder` and `AtMostOnce` hold; the run without the part still breaks a bound.
- **R2, several changes a step.** `Step(t, S)` for a nonempty set `S` of changes, at most an arrival
  then its departure at one place, numbered consecutively in one step, `MaxChanges` bounding the
  total. Expected: nothing changes in what holds; the state count grows.
- **R3, the hand-out as the code lets go of it.** An `owed` word set by `Step` and cleared by a take
  that finds nothing; `Finish` with nothing left lets go of the role; a thread whose `Attempt`
  finds the role held goes idle; the holder, after letting go, `Recheck`s `owed` and claims again.
  Replace `DrainBeforeLeave` with `LookAfterRelease`, whose removal (no recheck) must lose
  `Delivered` and `Quiet` as the current part does.
- **R4, refusal.** An attach at a place whose detach is untold is a `Refuse` step that changes no
  place and counts the refusal (`refused`), in place of a `Step` that is not enabled; add
  `RefusedOnlyWhenHeld`: a refusal happens only while the place holds an untold detach.
- **R5, undeclare.** `Undeclare(l)` takes `l` out of the table (`gone[l]`), enabled when no thread
  is calling `l` from another thread; `CallAndUndeclare(t, l)` for an undeclare from `l`'s own
  call. In the promise, an undeclared listener's `received` is a prefix of what it is owed and grows
  no more (`NothingAfterGone`); `Delivered` is owed only to listeners not gone.
- **R6, the on form of registration (3.1).** `since` in place of the snapshot (`Callable(t)` is the
  table filtered by `since[l] < cur[t]`); `RegisterBegin` (`from`, `since`, insert,
  `histories + 1`), `HistoryCall(l, p)` outside the lock reading `told[p]`, `RegisterEnd`
  (`histories - 1`, then a hand-out attempt by the registering thread); `TakeFor` and the take in
  `Finish` enabled only while `histories = 0`. Parts: `PauseForHistory` (without it a change taken
  during the walk is in the history and handed again: `AtMostOnce`) and `SinceFilter` (without it
  the change being told when `l` registered reaches `l` again: `AtMostOnce`).
- **R7, the history's source.** A part `HistoryOfAnnounced`, whose removal reads the history from
  the changes made rather than those announced (the code's `face_link_at` today). Expected without
  it: `AtMostOnce` (D1) and `InOrder` (D2). This pins the defect class to a run.
- **R8, a close.** Not modelled until the pinned zenoh-pico source says whether its close tells the
  listeners the departures (section 2.2); then either the promise ends at a close or it owes the
  departures, and the model follows.

## 5. What is not settled here

- Whether K3's on form stays beside its off form: 3.1 makes the two differ by the pause and where the
  history is called, which is small enough to ask the owner whether one form serves both.
- Close (R8).
- The measurements of 3.1's removal (the told notes and the replay rows), which this file does not
  claim.
