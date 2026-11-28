# Connection events of the pico C ABI: a TLA+ model for SCE's formal judge

A promise, a protocol that refines it, and their configurations, judged by
`sce-codegen formal models` (SCE ADR 0146) at the SCE revision watching-zenoh pins.
The model follows the owner's decision of 2026-11-28 on how a pico session tells its
connection listeners of the attach and the detach of its faces
(`docs/c-abi-migration/feat-conn-scout.md`, section 8, CN4 and K3).

Status, 2026-11-28: each run of `models.json` was run by hand by the formal track, outside the
judge, and answered as it declares.
- TLC: the 14 runs, unchanged by the inductive invariant and the range rewrite below; the
  holding runs' distinct states are recorded there (5,548 for `ConnEvents.cfg` and
  `ConnEvents_live.cfg`, 19,388 for `ConnEvents_four_changes.cfg`). Bounds: 2 places,
  2 listeners, 2 threads, 3 or 4 changes.
- Apalache 0.63.0: `IndInv` holds for base, step and implies at the three sizes of the
  inductive runs (places/listeners/threads/changes 2/2/2/3, 2/2/2/4 and 3/3/3/6), for every
  length of execution; taking out any one of the seven parts the inductive runs name breaks
  the step.

The judge itself waits for the SCE pin that carries `sce-codegen formal` (`docs/formal/README.md`,
section 4). This directory has its own manifest: the judge reads the modules beside the manifest
it is given, and only those.

## Files

| File | What it is |
|------|------------|
| `ConnEventsService.tla` | The promise (SCE ADR 0115, D1): what a listener may rely on, with no mechanism. Each change of a place is numbered; a listener registers at one instant, is handed an attach for every face attached as the announced changes stand, then every change announced after, each place's changes in order, none twice. `InOrder` and `AtMostOnce` are its sentences. |
| `ConnEvents.tla` | The protocol (D2): slots, sequence numbers, one deliverer, the "already announced" state, registration with history. Refines the promise (`Refines`), and states `SlotBound`, `AnnouncedByNumber`, `Delivered` (progress) and `Quiet` (must stay possible, D9). Its last section is the inductive invariant `IndInv` and its types `TypeOK`. |
| `ConnEvents.cfg` | Holds: `InOrder`, `AtMostOnce`, `SlotBound`, `AnnouncedByNumber`, `Refines`; 2 places, 2 listeners, 2 threads, 3 changes. Apalache checks `IndInv` at its constants too. |
| `ConnEvents_four_changes.cfg` | Holds: the same at 4 changes, the size the `HoldUntilDelivered` run needs. Apalache checks `IndInv` at its constants too. |
| `ConnEvents_wider.cfg` | Constants alone, for Apalache: 3 places, 3 listeners, 3 threads, 6 changes. No TLC run names it. |
| `apalache/` | For manual runs only, outside the judge: the three obligations of `IndInv` as Apalache configurations at each of the three sizes, and the start module the judge writes, to run Apalache without the judge ("Apalache without the judge" below). The judge reads `models.json` and the files beside it, not this directory. |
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

## Proved for every length of execution (Apalache)

TLC explores every state up to its bounds. `IndInv` (in `ConnEvents.tla`) is an
inductive invariant: every initial state satisfies it, and every step from a state that
satisfies it ends in one that does. Apalache checks both symbolically over every state
`IndInv` allows, reachable or not, so every reachable state satisfies it however long
the execution, and then checks that every such state satisfies the theorems.

| Obligation | What Apalache checks | Length |
|------------|----------------------|--------|
| base | `Init` implies `IndInv` | 0 |
| step | `TypeOK /\ IndInv /\ Next` implies `IndInv'` | 1 |
| implies | `TypeOK /\ IndInv` implies `SlotBound`, `InOrder`, `AtMostOnce`, `AnnouncedByNumber` | 0 |

`TypeOK` gives each variable a value of its type for Apalache to start from (a sequence
gets one only from `Gen(MaxChanges)`). `IndInv` implies every bound it states, so it
narrows nothing the invariant does not.

What `IndInv` says, in short: changes are announced in the order of their numbers; at
most one thread delivers, and its change is the last one announced; every announced
change has ended its delivery but that one; the slots hold exactly the changes not yet
delivered, each in its place's slot of its kind; a face is attached where the last change
of its place is an attach, and a detach not delivered is the last change of its place;
each place's already announced change is its last announced one; a listener is in the
table once it has registered, among the announced changes, and a deliverer calls exactly
the listeners registered before its change was announced; and what a listener was handed
is its history, then the changes delivered to it after, in number order. The comment
above it in `ConnEvents.tla` says why each part of the mechanism is needed for that.

`IndInv` names no part. Seven runs each take out one part whose absence breaks the
promise, and must find the step violated with the base holding: `TwoSlots`,
`HoldUntilDelivered`, `SeqOrder`, `OneDeliverer`, `ReplayInLock`, `InsertInLock`,
`SnapshotAtTake` (the `ConnEvents_without_*.cfg` configurations, whose constants are
all the judge reads). No run takes out `CallOutsideLock` or `DrainBeforeLeave`: the
promise holds without them, and `IndInv` does not depend on them.

### At which sizes

Apalache fixes every constant, so each run is a proof at its constants, for every length
of execution:

| Configuration | Places | Listeners | Threads | Changes |
|---------------|--------|-----------|---------|---------|
| `ConnEvents.cfg` | 2 | 2 | 2 | 3 |
| `ConnEvents_four_changes.cfg` | 2 | 2 | 2 | 4 |
| `ConnEvents_wider.cfg` | 3 | 3 | 3 | 6 |

At the first two, TLC's exploration already covers every reachable state, because
`MaxChanges` bounds every execution there. The proof adds the wider size, which TLC does
not explore. It is not a proof for every number of places, listeners, threads or changes:
that needs a proof of `IndInv` with the constants left open (TLAPS). `IndInv` has no
clause that depends on a size, so it is the invariant such a proof would start from.

### What stays bounded

- Progress: `Delivered` under `LiveSpec`, and `Quiet` staying possible, are TLC's, at
  the sizes of their configurations.
- Refinement: `Refines` (every step is a step of the promise, or leaves it unchanged) is a
  property of steps, and TLC checks it at its sizes. The judge checks state invariants
  only. What a state can say of the mapping is proved: the promise's sentences
  (`InOrder` and `AtMostOnce` are the promise's, read through the mapping) and
  `AnnouncedByNumber` (the count the mapping reads as announced is the changes numbered 1
  to that count, in order, and listeners hold only those).
- `MaxChanges` bounds the changes. Apalache gives each sequence a capacity, so the
  history variables are bounded by it in every run.

### The range rewrite

Apalache bounds a range `a..b` by its constant ends only. `ReplayOf`, `OwedSet` and
`Up` (in `ConnEventsService.tla`) and `SlotBound` drew numbers from `1..Len(made)` or
`1..n`. They now draw from `1..MaxChanges` and cut at the length. Every state TLC
reaches has `Len(made) <= MaxChanges`, so the definitions are the same there, and the
14 TLC runs answered as before, with the same state counts.

## Commands

At the pinned SCE revision, with `sce-codegen` built from it (`--features cli`):

```sh
sce-codegen formal install
# first time: writes "states" into the three holding runs of models.json
sce-codegen formal models --manifest <dir>/models.json --record
# from then on, in the gate
sce-codegen formal models --manifest <dir>/models.json
```

`<dir>` is `docs/formal/conn-events`. The
`decision` field of `models.json` names the wz document. Edit it if the section moves.

`formal models` runs the inductive runs too: for each, the obligations in order, each
with the CONSTANTS of the configuration it names and nothing else of it.

### Apalache without the judge

The holding obligations only (the seven violating runs are the judge's). Apalache is the
pinned one (`~/.local/apalache/0.63.0/bin/apalache`, after `sce-codegen formal install`),
on the pinned Java runtime (`~/.local/jre/<version>`):

```sh
APALACHE=~/.local/apalache/0.63.0/bin/apalache
export JAVA_HOME=~/.local/jre/<version> PATH=~/.local/jre/<version>/bin:$PATH
S=$(mktemp -d)
cp <dir>/*.tla <dir>/apalache/* "$S"/
echo '{}' > "$S"/apalache.json
cd "$S"
for size in ConnEvents ConnEvents_four_changes ConnEvents_wider; do
  for ob in base:0 step:1 implies:0; do
    "$APALACHE" check --config-file=apalache.json --config="${size}_${ob%:*}.cfg" \
      --length="${ob#*:}" --discard-disabled=false --no-deadlock --out-dir=out \
      ConnEventsInductive.tla > "${size}_${ob%:*}.log" 2>&1
    echo "${size} ${ob%:*}: $?"
  done
done
```

Each line must print `0` (Apalache's status for no violation; 12 is a violation, any
other judged nothing). The configurations name their invariants, so no `--inv` is given.
