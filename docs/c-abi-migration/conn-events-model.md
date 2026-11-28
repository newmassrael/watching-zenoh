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
