# The read task's standing hand-outs: a TLA+ model for SCE's formal judge

A protocol and its configurations, judged by `sce-codegen formal models` (SCE ADR 0146) at the SCE
revision watching-zenoh pins. It is the protocol by which a session's deliveries hold a let-go
deferred behind every call in flight while the read task's thread stands: a hand-out of that
thread's takes the owner's place where it is free, uncounted, and parks by letting it go, after
which the thread reads what is owed; where the place is held, it is counted in and out as any
delivery is
(`crates/wz-capi-coop/src/engine/deliveries.rs`, `Deliveries::hand`; the design is section 8.10 of
`docs/design/receive-one-reader.md`). This directory has its own manifest: the judge reads the
modules beside the manifest it is given, and only those.

Status, 2026-12-12: written with the protocol; parsed by SANY. No run has been made yet, so
`models.json` records no count of states: the first judgement records them (`--record`).

## Files

| File | What it is |
|------|------------|
| `StandingDeliveries.tla` | The protocol: S, the standing thread, parked or handing, counted where the owner's place is held; N, a thread whose delivery is counted in and out and takes the owner's place where it is free; D, a thread that defers let-goes one after another and waits after each until none is owed. It states `Protected`, `RunOnce`, `NoPayUnderLock` and `Bounded`, and the progress `Paid`. |
| `StandingDeliveries.cfg` | Holds: the four invariants; two hand-outs of S, two deliveries of N, two let-goes. |
| `StandingDeliveries_live.cfg` | Holds: `Paid` under `LiveSpec`, the fairness of each thread. |
| `StandingDeliveries_live_without_fairness.cfg` | Violates `Paid` under `Spec`: a thread that stops for good inside its hand-out leaves its let-go linked. |
| `StandingDeliveries_without_*.cfg` | One part taken out each; the table below. |
| `models.json` | The manifest, in the format of SCE's `schemas/sce-formal-models.v1.schema.json`. |

## What each part keeps

| Part | What it keeps | Without it TLC is to find |
|------|---------------|---------------------------|
| `ParkStoresFirst` | the park lets the owner's place go before it reads what is owed | a let-go linked with no call in flight and no payer on its way (`Bounded`): a deferral counted between the read and the store read the hand-out in flight |
| `ParkReadsOwed` | the park reads what is owed, and pays it where none is in flight | the same (`Bounded`) |
| `DeferCountsFirst` | a deferral counts its let-go owed before it reads what is in flight | the same (`Bounded`): the hand-out it read in flight parks between its read and its count |
| `InFlightReadsOwner` | whether a delivery is in flight reads the owner's place beside the count, which the standing thread's hand-out holds uncounted | a let-go run while a call in flight when it was counted owed still runs (`Protected`) |
| `TakeWhole` | a payer takes the whole list out under the lock | one let-go run twice (`RunOnce`) |
| `RunOutsideLock` | a payer runs what it took with no lock held | a let-go run under the lock (`NoPayUnderLock`) |

`Bounded` is the bound of a wait for what is owed: a let-go linked always has a call in flight or a
payer on its way, so the wait lasts the calls in flight when the let-go was counted owed, one
hand-out on the standing thread, and never that thread's wait for its next read. zenoh-pico's bound
is the same: an undeclaration waits on the subscriber's sync group, which the copy of the
subscriptions one message's hand-out took holds until that hand-out ends
(`vendor/zenoh-pico/src/net/primitives.c` @ `_z_undeclare_subscriber`,
`vendor/zenoh-pico/src/session/subscription.c` @ `_z_trigger_subscriptions_impl`).

## Not modelled

A hand-out of the standing thread inside its own (a callback's put to the session's own
subscribers), which finds the owner's place its own and is no delivery: held by the test
`a_hand_out_inside_a_standing_hand_out_parks_nothing` of `deliveries.rs`. The places beside the
owner and the list of the threads beside it, which `active` counts alike: a counted delivery
that finds the owner's place held takes none here. A let-go owed by a guard
(`Deliveries::owe`), paid as it drops. The waits' gate and their telling, which are the code's
as before this protocol.
