# Connection events of the pico C ABI: a TLA+ model for SCE's formal judge

A promise, a protocol that refines it, and their configurations, judged by
`sce-codegen formal models` (SCE ADR 0146) at the SCE revision watching-zenoh pins.
The model follows the owner's decision of 2026-11-28 on how a pico session tells its
connection listeners of the attach and the detach of its faces
(`docs/c-abi-migration/feat-conn-scout.md`, section 8, CN4 and K3).

Status, 2026-11-28: each configuration was run by hand with TLC by the formal track, outside the
judge, and answered as `models.json` declares; the holding runs' distinct states are recorded
there (5,548 for `ConnEvents.cfg` and `ConnEvents_live.cfg`, 19,388 for
`ConnEvents_four_changes.cfg`). Bounds: 2 places, 2 listeners, 2 threads, 3 or 4 changes. The
judge itself waits for the SCE pin that carries `sce-codegen formal` (`docs/formal/README.md`,
section 4). This directory has its own manifest: the judge reads the modules beside the manifest
it is given, and only those.

## Files

| File | What it is |
|------|------------|
| `ConnEventsService.tla` | The promise (SCE ADR 0115, D1): what a listener may rely on, with no mechanism. Each change of a place is numbered; a listener registers at one instant, is handed an attach for every face attached as the announced changes stand, then every change announced after, each place's changes in order, none twice. `InOrder` and `AtMostOnce` are its sentences. |
| `ConnEvents.tla` | The protocol (D2): slots, sequence numbers, one deliverer, the "already announced" state, registration with history. Refines the promise (`Refines`), and states `SlotBound`, `Delivered` (progress) and `Quiet` (must stay possible, D9). |
| `ConnEvents.cfg` | Holds: `InOrder`, `AtMostOnce`, `SlotBound`, `Refines`; 2 places, 2 listeners, 2 threads, 3 changes. |
| `ConnEvents_four_changes.cfg` | Holds: the same at 4 changes, the size the `HoldUntilDelivered` run needs. |
| `ConnEvents_live.cfg` | Holds under `LiveSpec`: `Delivered` and `Refines`; `Quiet` always possible. |
| `ConnEvents_live_without_fairness.cfg` | `Delivered` fails without the deliverers' fairness. |
| `ConnEvents_without_*.cfg` | One part taken out each; see below. |
| `ConnEvents_possible_without_drain_before_leave.cfg` | `Quiet` is lost without `DrainBeforeLeave`. |
| `models.json` | The manifest (`"v": 1`): both modules, the parts, every run and what it must answer. |

## The parts, and what each one's absence breaks

| Part | Mechanism | Without it | Promise |
|------|-----------|------------|---------|
| `TwoSlots` | a place has an attach slot and a detach slot | one slot: a detach written over its attach before the attach is taken, and a listener is handed the detach of a face it never heard come: `InOrder` | broken |
| `HoldUntilDelivered` | a detached place is not attached again until its detach is delivered | a third undelivered change at one place: `SlotBound`; at 4 changes a detach is written over before it is taken | broken |
| `SeqOrder` | a deliverer takes the change with the lowest number | a detach handed out before its attach: `InOrder` | broken |
| `OneDeliverer` | one thread delivers at a time | the later change's calls overtake the earlier one's: `InOrder` | broken |
| `ReplayInLock` | history read inside the lock that inserts the listener | read after that lock is released: a change announced in between is handed out by its deliverer and again by the history: `AtMostOnce` | broken |
| `InsertInLock` | listener inserted before the lock its history was read in is released | inserted after: a change announced in between is in neither, and its place's next change arrives without it: `InOrder` | broken |
| `CallOutsideLock` | a listener is called with the lock released | a callback that reads the faces waits on its own deliverer: `Delivered` | kept |
| `SnapshotAtTake` | the listeners a change goes to are fixed in the same lock section that announces it | the deliverer calls the table as it stands: a listener registered mid-delivery gets the change in its history and again from the deliverer: `AtMostOnce` | broken |
| `DrainBeforeLeave` | a deliverer takes the next change, if there is one, before it stops | a change reported mid-delivery, by a thread that found a deliverer at work, waits for an engine step that may never come: `Delivered`, and `Quiet` is lost | kept |

The decision does not name the last two. The model shows that both are needed.

## Assumptions about the engine, to check against feat-conn-scout.md

1. The session lock is one lock. An engine step that changes a face, a deliverer's
   take and finish, and a registration each run inside it, and each is one atomic
   step in the model.
2. An engine step reports at most one face change.
3. Delivery point: the thread that ran an engine step tries to deliver after the step.
   No idle poll does. A change is delivered once every listener it was handed to has
   returned, and its slot is freed only then.
4. Reuse point: a place is attached again only once its detach slot is empty, which
   means its detach has been delivered.
5. Delivery right: one deliverer, claimed inside the lock when a thread finds no
   deliverer active. It is kept across the finish and the next take while the slots
   still hold a change.
6. "Already announced" is set when a deliverer takes a change, in the same lock section
   that fixes the listeners it will call (the snapshot).
7. A delivery callback may read the faces (`z_info_transports`, `z_info_links`), which
   takes the session lock. It returns.
8. A history callback is called inside the lock and does not take it. One that did
   would wait on itself, as zenoh-pico's does.
9. Listeners are never undeclared (an undeclare is not modelled). A place attached
   again holds a new face.

## Left open by the decision

- A listener that registers while a delivery is under way stays correct only if the
  announce mark and the listener snapshot are taken in one lock section
  (`SnapshotAtTake`). If the mark is set at the finish instead, that change is lost
  to the new listener. If the deliverer reads the live table, the listener gets it twice.
- With one deliverer at a time, the deliverer must check again before it gives up the
  role (`DrainBeforeLeave`). Otherwise a change reported during a delivery waits.
- The history is called inside the lock, as zenoh-pico's is, while ordinary deliveries
  are called outside it. If the history were called after the release, a delivery to
  the new listener could overtake its history. Something would then have to order the
  two, for example the registering thread taking the delivery right for its history.
- A place is held until its detach is delivered, so a slow listener holds places. When
  every place is held, a new connection has no place. What the engine does then is not
  decided.
- Undeclaring a listener while a deliverer holds a snapshot that includes it is not
  decided or modelled.

## Commands

At the pinned SCE revision, with `sce-codegen` built from it (`--features cli`):

```sh
sce-codegen formal install
# first time: writes "states" into the three holding runs of models.json
sce-codegen formal models --manifest <dir>/models.json --record
# from then on, in the gate
sce-codegen formal models --manifest <dir>/models.json
```

`<dir>` is `docs/formal/conn-events`. The `decision` field of `models.json` names the wz
document. Edit it if the section moves.
