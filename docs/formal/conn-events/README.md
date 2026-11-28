# Connection events of the pico C ABI: a TLA+ model for SCE's formal judge

A promise, a protocol that refines it, and their configurations, judged by
`sce-codegen formal models` (SCE ADR 0146) at the SCE revision watching-zenoh pins.
The model follows the owner's decision of 2026-11-28 on how a pico session tells its
connection listeners of the attach and the detach of its faces
(`docs/c-abi-migration/feat-conn-scout.md`, section 8, CN4 and K3), as DEC2 and the
request R1 to R8 of `docs/c-abi-migration/conn-events-model.md` (sections 3 and 4) state it
after comparing the model with the engine.

Status, 2026-11-28: R1 to R8 are applied, and the dial role's reserve at the bound is a parameter
of a run (`DialReserve`). The formal track ran every run of `models.json` by hand, outside the
judge, with TLC and with Apalache 0.63.0 ("The run of R1 to R8" below): TLC's 26 runs answered as
declared, and `IndInv` holds for base, step and implies at the sizes of `ConnEvents.cfg` and
`ConnEvents_four_changes.cfg` and for the base at `ConnEvents_wider.cfg`, whose step and implies
are in progress. The model before R1 to R8 (25c40fbc26) answered as its manifest declared, with
TLC and with Apalache.

The judge itself waits for the SCE pin that carries `sce-codegen formal` (`docs/formal/README.md`,
section 4). This directory has its own manifest: the judge reads the modules beside the manifest
it is given, and only those.

## Files

| File | What it is |
|------|------------|
| `ConnEventsService.tla` | The promise (SCE ADR 0115, D1): what a listener may rely on, with no mechanism. Each change of a place is numbered; a listener registers at one instant, is handed its history a place at a time (an attach for every face attached as the announced changes stand), then every change announced after, each place's changes in order, none twice; once undeclared, or closed with the session, it is handed nothing more. `InOrder`, `AtMostOnce` and `NothingAfterGone` are its sentences. |
| `ConnEvents.tla` | The protocol (D2 after DEC2): slots emptied at the take, steps of several changes, a pool that refuses and a dial place that waits, the hand-out with `owed` and a look after its release, registration in one span with a paused hand-out and a history walked a place at a time, undeclare, close. Refines the promise (`Refines`), and states `SlotBound`, `InFlightBound`, `RefusedOnlyWhenHeld`, `NoLostWakeUp`, `AnnouncedByNumber`, the progress `Delivered` and `DialReturns`, and `Quiet` (must stay possible, D9). Its last section is the inductive invariant `IndInv` and its types `TypeOK`. |
| `ConnEvents.cfg` | Holds: the eight invariants and `Refines`; a pool of 2 places and the dial's, 2 listeners, 2 threads, 3 changes, the session may close. Apalache checks `IndInv` at its constants too. |
| `ConnEvents_four_changes.cfg` | Holds: the same at 4 changes, with a pool of 1 place and a session never closed, so that TLC finishes. Apalache checks `IndInv` at its constants too. |
| `ConnEvents_wider.cfg` | Constants alone, for Apalache: a pool of 3 places and the dial's, 3 listeners, 3 threads, 6 changes. No TLC run names it. |
| `ConnEvents_live.cfg` | Holds under `LiveSpec`: `Delivered`, `DialReturns`, `Refines`; `Quiet` always possible; the session may close; a pool of 1 place. |
| `ConnEvents_live_open.cfg` | The same with a session never closed (`Closes = FALSE`), where `Quiet` must stay possible by the hand-out alone. |
| `ConnEvents_reaches_pool_reuse.cfg`, `ConnEvents_reaches_mixed_refusal.cfg` | Witnesses at `ConnEvents.cfg`'s constants: each must violate an invariant that says a state is never reached (`PoolReuseUnreached`, `MixedRefusalUnreached`), which shows the holding size reaches it. |
| `ConnEvents_live_without_fairness.cfg` | `Delivered` fails without the deliverers' fairness. |
| `ConnEvents_dial_without_fairness.cfg` | `DialReturns` fails with the dial role's fairness alone (`DialOnlySpec`). |
| `ConnEvents_without_*.cfg`, `ConnEvents_possible_without_look_after_release.cfg` | One part taken out each; see below. |
| `apalache/` | For manual runs only, outside the judge: the three obligations of `IndInv` as Apalache configurations at each of the three sizes, and the start module the judge writes ("Apalache without the judge" below). The judge reads `models.json` and the files beside it, not this directory. |
| `models.json` | The manifest (`"v": 1`): both modules, the parts, every run and what it must answer. |

`Closes` and `DialReserve` are parameters of a run, not parts: `Closes` says whether a close
may happen at all; `DialReserve`, on only in the runs that check `DialReturns`, says whether a
change that leaves the dial role's place without a face keeps one change of the bound for the
role's return ("Bound" below).

What each holding size covers:
- `ConnEvents.cfg` (a pool of 2 and the dial's place, 2 listeners, 2 threads, 3 changes, may
  close, no reserve): every action at the size where the pool has two places. Two runs show
  that it reaches the states a pool of two is for: a pool place attached, lost and attached
  again (`ConnEvents_reaches_pool_reuse.cfg`), and an arrival refused with one place held by
  a detach not taken and the other with a face (`ConnEvents_reaches_mixed_refusal.cfg`). A
  close can follow any state with no call under way.
- `ConnEvents_four_changes.cfg` (a pool of 1 and the dial's place, 4 changes, never closed, no
  reserve): a place's fourth change, a pool place used again beside the dial role's return,
  and an arrival refused for a held place and for a full one. With a pool of 2 and a close it
  ran past 11 million states without finishing.
- `ConnEvents_live.cfg` and `ConnEvents_live_open.cfg` (a pool of 1, 3 changes, with the
  reserve): progress and `Quiet`, with and without a close; a smaller graph for the check that
  `Quiet` stays possible.
- The counts a violating run needs are its own: the run without `HoldUntilTaken` that breaks
  `InFlightBound` is at 4 changes (a pool of 1, 1 listener), and the one that breaks
  `SlotBound` at 4. The liveness and `Quiet` runs that take a part out use a pool of 1.

## The parts, and what each one's absence breaks

| Part | Mechanism | Without it (the run that shows it) | Promise | `IndInv` step |
|------|-----------|------------------------------------|---------|-----------------|
| `TwoSlots` | a place has an attach slot and a detach slot | one slot: a detach written over its attach before the attach is taken, and a listener handed the detach of a face it never heard come: `InOrder` | broken | fails |
| `HoldUntilTaken` | an attach is not admitted at a place whose detach slot holds a change not taken | an attach written over one not taken: `SlotBound` (4 changes); four changes of a place undelivered: `InFlightBound` (4 changes) | broken | fails |
| `SeqOrder` | a take takes the change of the least number | a detach handed out before its attach: `InOrder`; the changes taken are not those numbered 1 to their count: `AnnouncedByNumber` | broken | fails |
| `OneDeliverer` | one thread holds the hand-out at a time | the later change's call returns before the earlier one's: `InOrder` | broken | fails |
| `LookAfterRelease` | a thread that lets go of the hand-out looks at `owed` again | a change reported while the hand-out is let go, by a thread that found it held, waits for an engine step that may never come: `Delivered`, `NoLostWakeUp`, and `Quiet` is lost (with no close) | kept | fails |
| `CallOutsideLock` | a listener and a history are called with the lock let go | a callback that reads the faces waits on its own caller: `Delivered` | kept | holds |
| `PauseForHistory` | no change is taken while a history is under way | a change taken during the walk is handed out and again in the history: `AtMostOnce` | broken | fails |
| `SinceFilter` | a change goes only to listeners whose since is below its number | the change being told when a listener registered, in its history, reaches it again from the live table: `AtMostOnce` | broken | fails |
| `RegisterInOneSpan` | since, the insert and the pause in one span of the lock | a change taken between the read of since and the insert reaches the listener neither by the hand-out nor in its history, and its place's next change arrives without it: `InOrder` | broken | fails |
| `HistoryOfAnnounced` | a place's history is its announced state, read from its slots and whether a face stands | the history read from the faces that stand: an arrival held untold handed in the history and again (D1): `AtMostOnce`; a face whose loss is held untold left out of the history, then its detach handed (D2): `InOrder` | broken | fails |
| `CountApart` | a refusal is recorded by its cause | every refusal recorded held, one made with the pool full of faces too: `RefusedOnlyWhenHeld` | kept | fails |
| `WaitForCall` | an undeclare waits for a call of its listener on another thread | the undeclare returns while the call is under way, and the call hands the listener its change after: `NothingAfterGone` | broken | fails |
| `RetireOwnCall` | an undeclare from the listener's own call retires the call and returns | it waits on itself and the hand-out it holds is never let go (D4): `Delivered` | kept | holds |

Gone with R1 to R8: `ReplayInLock` (the off form of K3, out of scope with DEC2),
`InsertInLock` (into `RegisterInOneSpan`), `SnapshotAtTake` (replaced by `SinceFilter`),
`DrainBeforeLeave` (replaced by `LookAfterRelease`: the take in `Finish` is the code's
inner loop and always happens) and `HoldUntilDelivered` (now `HoldUntilTaken`).

## Assumptions about the engine, as conn-events-model.md section 2 read them

1. An engine step, a take, the end of a delivery, a registration's span and the read of
   one place of a history are each one atomic step. The code has five locks; the model
   keeps one, and the lost wake-up argument rests on the order of `owed`'s store under
   the lock and its load after the release (section 3.2), which the model has as the
   separate steps `Release` and `Recheck`.
2. An engine step may report several changes at several places, an arrival and its
   departure at one place among them (a group's end, a round of tasks). The model makes
   them one at a time while the stepping thread holds the lock (`holder`), so no other
   thread acts between them, and the step ends with `StepEnd` (R2).
3. Delivery point: the thread that ran an engine step tries the hand-out after the step,
   and so does a thread that ended a history; a change's slot is emptied at the take,
   before any listener is called (R1).
4. Reuse point: an attach is admitted at a place only once its detach slot is empty,
   which is once the detach is taken (R1, R4).
5. The hand-out: one holder, claimed when a thread finds none; it takes until a take finds
   nothing (which clears `owed`) or is paused, lets go, and looks at `owed` again (R3).
6. There is no "already announced" mark: a place's announced state is read from what its
   slots hold and whether a face stands (section 3.1's five rows). `told` is a history
   variable only the proof reads (R7). The listeners a change goes to are the table as it
   stands at each call, filtered by since (R6).
7. A delivery callback and a history callback may read the faces, which takes the lock,
   and return.
8. The history is walked in the on form of K3, the one DEC2 keeps: a place at a time,
   each read under the lock and called with none held, the hand-out paused meanwhile, and
   the walk inside the declare (R6).
9. A listener may be undeclared once its declare returned, from another thread or from
   its own callback (R5); an undeclare under way returns once it may (`UndeclareFair` in
   `LiveSpec`), as a callback does. A close tells nothing, drops what is held untold and ends every
   listener; it happens only while no call and no history is under way (R8). A place
   attached again holds a new face.

Bound: `MaxChanges` bounds the changes. In the runs that check `DialReturns` (`DialReserve`), a
change that leaves the dial role's place without a face keeps one more change of the bound for
the role's return (`Fits`), so that the bound never stands between the dial role and its place
and `DialReturns` says something at the bound. That is an artifact of bounding, which the code
does not have, and it narrows what the pool may do while the dial role has no face (at
`ConnEvents.cfg`'s size it left the pool two changes, so a pool place was never used again), so
every other run has it off.

## Left open

- A history callback is called with no lock held, so it may call into the session; the
  hand-out is paused while it runs, so a slow history callback delays every listener's
  next change. Nothing bounds how long.
- A place is held until its detach is taken, and the take waits for the calls of the
  change before it, so a slow listener holds places; every place held, an arrival to the
  pool is refused (DEC2 (c)), and the dial role waits for its own place.
- A close from inside a callback, and a close while a history is under way, are not
  modelled.

## The run of R1 to R8

By hand, outside the judge, on 2026-11-28, with `DialReserve` a parameter of a run.

TLC, the 26 runs of `models.json`, each as declared. The four holding runs hold, their distinct
states recorded in `models.json`:

| Run | Distinct states | `DialReserve` | Also |
|-----|-----------------|---------------|------|
| `ConnEvents.cfg` | 3,337,596 | FALSE | |
| `ConnEvents_four_changes.cfg` | 5,169,983 | FALSE | |
| `ConnEvents_live.cfg` | 616,049 | TRUE | `Quiet` possible from every state (AG EF), the session may close |
| `ConnEvents_live_open.cfg` | 613,115 | TRUE | `Quiet` possible from every state (AG EF), never closed |

`DialReserve` is TRUE in `ConnEvents_live.cfg`, `ConnEvents_live_open.cfg` and
`ConnEvents_dial_without_fairness.cfg`, the runs that check `DialReturns`, and FALSE in every
other. With it off the pool may take every change of the bound, which is why the two holding
safety runs count more states than before it was a parameter (2,031,468 and 2,931,643), and why
the run without `HoldUntilTaken` that breaks `InFlightBound` needs four changes, not five.

The twenty runs that take a part or a fairness out each break the property they declare. A run
that checks one temporal property is reported by TLC as a temporal violation without its name;
each such configuration names one property, given here.

| Run | Without | Breaks |
|-----|---------|--------|
| `ConnEvents_without_two_slots.cfg` | `TwoSlots` | `InOrder` |
| `ConnEvents_without_hold_until_taken.cfg` | `HoldUntilTaken` | `SlotBound` |
| `ConnEvents_without_hold_until_taken_in_flight.cfg` | `HoldUntilTaken` | `InFlightBound` (4 changes) |
| `ConnEvents_without_seq_order.cfg` | `SeqOrder` | `InOrder` |
| `ConnEvents_without_seq_order_announced.cfg` | `SeqOrder` | `AnnouncedByNumber` |
| `ConnEvents_without_one_deliverer.cfg` | `OneDeliverer` | `InOrder` |
| `ConnEvents_without_look_after_release.cfg` | `LookAfterRelease` | `Delivered` (temporal) |
| `ConnEvents_without_look_after_release_wake_up.cfg` | `LookAfterRelease` | `NoLostWakeUp` |
| `ConnEvents_possible_without_look_after_release.cfg` | `LookAfterRelease` | `Quiet` not always possible (AG EF false) |
| `ConnEvents_without_call_outside_lock.cfg` | `CallOutsideLock` | `Delivered` (temporal) |
| `ConnEvents_without_pause_for_history.cfg` | `PauseForHistory` | `AtMostOnce` |
| `ConnEvents_without_since_filter.cfg` | `SinceFilter` | `AtMostOnce` |
| `ConnEvents_without_register_in_one_span.cfg` | `RegisterInOneSpan` | `InOrder` |
| `ConnEvents_without_history_of_announced.cfg` | `HistoryOfAnnounced` | `AtMostOnce` |
| `ConnEvents_without_history_of_announced_detach.cfg` | `HistoryOfAnnounced` | `InOrder` |
| `ConnEvents_without_count_apart.cfg` | `CountApart` | `RefusedOnlyWhenHeld` |
| `ConnEvents_without_wait_for_call.cfg` | `WaitForCall` | `NothingAfterGone` |
| `ConnEvents_without_retire_own_call.cfg` | `RetireOwnCall` | `Delivered` (temporal) |
| `ConnEvents_live_without_fairness.cfg` | the deliverers' fairness | `Delivered` (temporal) |
| `ConnEvents_dial_without_fairness.cfg` | the deliverers' fairness (`DialOnlySpec`) | `DialReturns` (temporal) |

The judge has no form for a state a size must reach, so the two witnesses are declared as runs
that must fail, each on `ConnEvents.cfg`'s constants with nothing taken out; the state TLC finds
is the witness:

| Run | Breaks | The state reached |
|-----|--------|-------------------|
| `ConnEvents_reaches_pool_reuse.cfg` | `PoolReuseUnreached` | one pool place attached, detached and attached again |
| `ConnEvents_reaches_mixed_refusal.cfg` | `MixedRefusalUnreached` | an arrival refused for a held place while the places held are a non-empty proper subset of `Pool`: one place held, the other with a face |

Apalache, the inductive runs of `models.json`:

| Configuration | base | step | implies |
|---------------|------|------|---------|
| `ConnEvents.cfg` | holds | holds | holds |
| `ConnEvents_four_changes.cfg` | holds | holds | holds |
| `ConnEvents_wider.cfg` | holds | in progress | in progress |
| each of the eleven `ConnEvents_without_*.cfg` of `inductive` | holds | violated | not asked |

`Fits` is read only by steps, so the step was run again after `DialReserve`: it holds at the base
and the four-change sizes, and each of the eleven runs that take a part out breaks it again. The
base reads `Init` and implies reads a state, neither `Fits`, so their earlier answers stand. The
wider size's step and implies were still running when this was recorded; their answer comes in a
commit of its own. Until it does, `IndInv` is proved for every length of execution at the first
two sizes only.

The dial role's return is not given a bound of its own beside `MaxChanges`: `made` would then
grow past `MaxChanges`, longer than `Gen(MaxChanges)` lets `TypeOK` give it, so `IndInv` would
not range over the states it reaches; the reserve keeps the return inside the one bound instead.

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
| implies | `TypeOK /\ IndInv` implies `SlotBound`, `InFlightBound`, `InOrder`, `AtMostOnce`, `NothingAfterGone`, `RefusedOnlyWhenHeld`, `NoLostWakeUp`, `AnnouncedByNumber` | 0 |

`TypeOK` gives each variable a value of its type for Apalache to start from (a sequence
gets one only from `Gen(MaxChanges)`). `IndInv` implies every bound it states, so it
narrows nothing the invariant does not.

What `IndInv` says, by conjunct (the names are the comments' in `ConnEvents.tla`):
- I-types: the values the steps keep in their sets.
- I-order: changes taken in the order of their numbers, none before it is made, and the
  stamp of the last one taken (`lastTaken`) is the count taken.
- I-one: at most one thread holds the hand-out, and the change it tells is the last one
  taken; a thread that tells no change holds no change, listeners or call; a call is of a
  listener whose since is below the change and that has not had it.
- I-ended: every change taken has ended its delivery but the one being told.
- I-slots: while open, the slots hold exactly the changes made and not taken, the numbers
  above the count taken, each in its place's slot of its kind; two changes not taken at a
  place are of two kinds.
- I-last: a face stands exactly where its place's last change is an attach, and a detach
  not taken is the last change of its place.
- I-told and I-announced: `told` is each place's last change taken, and the announced state
  read from the slots and whether a face stands is standing exactly when that change is
  an attach, as that attach (section 3.1's table as a fact of every reachable state).
- I-wake: `NoLostWakeUp`. I-refused: `RefusedOnlyWhenHeld`.
- I-table: a listener is in the table exactly while registered, not undeclared and the
  session open; its since is its registration point; while its history is under way
  nothing has been taken since it registered and nothing handed to it by the hand-out;
  a listener in the table has been handed every change above its since but the one a
  deliverer has still to hand it.
- I-gone: once its undeclare returned, no thread but its own retired call is calling it,
  and it holds what it held then.
- I-handed: what a listener was handed is, place by place, the history of the places its
  walk has passed, then the changes above its since up to the last one handed to it, in
  number order.
- I-closed: once closed, every listener is gone, no thread tells, tries, calls or
  registers, and nothing is owed.

The comment above it in `ConnEvents.tla` says why each part is needed for that.

`IndInv` names no part. Eleven runs each take out one part it rests on and must find the
step violated with the base holding: `TwoSlots`, `HoldUntilTaken`, `SeqOrder`,
`OneDeliverer`, `LookAfterRelease`, `PauseForHistory`, `SinceFilter`,
`RegisterInOneSpan`, `HistoryOfAnnounced`, `CountApart`, `WaitForCall` (each a
`ConnEvents_without_*.cfg`, whose constants are all the judge reads). `CallOutsideLock`
and `RetireOwnCall` keep progress only: `IndInv` does not depend on them and no
inductive run takes them out.

### At which sizes

Apalache fixes every constant, so each run is a proof at its constants, for every length
of execution:

| Configuration | Pool | Dial place | Listeners | Threads | Changes |
|---------------|------|------------|-----------|---------|---------|
| `ConnEvents.cfg` | 2 | 1 | 2 | 2 | 3 |
| `ConnEvents_four_changes.cfg` | 1 | 1 | 2 | 2 | 4 (never closed) |
| `ConnEvents_wider.cfg` | 3 | 1 | 3 | 3 | 6 |

At the first two, TLC's exploration already covers every reachable state, because
`MaxChanges` bounds every execution there. The proof adds the wider size, which TLC does
not explore. If Apalache cannot finish the wider size in the time the gate gives it, the
size to fall back to is a pool of 3 and the dial's place, 3 listeners, 2 threads and 5
changes, written into `ConnEvents_wider.cfg` and the three `apalache/ConnEvents_wider_*.cfg`. It
is not a proof for every number of places, listeners, threads or changes: that needs a
proof of `IndInv` with the constants left open (TLAPS). `IndInv` has no clause that
depends on a size, so it is the invariant such a proof would start from.

### What stays bounded

- Progress: `Delivered` and `DialReturns` under `LiveSpec`, and `Quiet` staying possible,
  are TLC's, at the sizes of their configurations. `NoLostWakeUp`, the safety half of
  `Delivered` (no change left with no thread to hand it out), is proved.
- Refinement: `Refines` (every step is a step of the promise, or leaves it unchanged) is a
  property of steps, and TLC checks it at its sizes. The promise hands a history a place
  at a time (`HistoryStep`), the protocol's walk is mapped to it (`walking <- pending`),
  and a registration's end is no step of the promise. What a state can say of the mapping
  is proved: the promise's sentences (`InOrder`, `AtMostOnce`, `NothingAfterGone`) and
  `AnnouncedByNumber`.
- `MaxChanges` bounds the changes. Apalache gives each sequence a capacity, so the
  history variables are bounded by it in every run.

## Commands

At the pinned SCE revision, with `sce-codegen` built from it (`--features cli`):

```sh
sce-codegen formal install
# first time: writes "states" into the four holding runs of models.json
sce-codegen formal models --manifest <dir>/models.json --record
# from then on, in the gate
sce-codegen formal models --manifest <dir>/models.json
```

`<dir>` is `docs/formal/conn-events`. The
`decision` field of `models.json` names the wz documents. Edit it if a section moves.

`formal models` runs the inductive runs too: for each, the obligations in order, each
with the CONSTANTS of the configuration it names and nothing else of it.

### Apalache without the judge

The holding obligations only (the eleven violating runs are the judge's). Apalache is the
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
