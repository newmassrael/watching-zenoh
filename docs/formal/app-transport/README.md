# The program's transport: a TLA+ model for SCE's formal judge

A promise, a protocol that refines it, and their configurations, in the form of
`docs/formal/README.md` (SCE ADR 0115: a promise module at level 1, a protocol at level 2, a
configuration per part that must fail without it, progress with the fairness it stands on). The
model is of the contract of `zext_transport_t` (`crates/wz-capi-core/include/zext.h`, section
"the program's transport") as the table of a transport's links keeps it
(`crates/wz-session-core/src/app_link_table.rs`, the machine `sources/session/app_link.scxml`, the
host `crates/wz-session-core/src/app_transport.rs`), for every engine: both engines drive the same
table through the same host.

Status, 2026-12-01: every configuration here was run with TLC 1.7.4 and answered as
`models.json` declares. The model found four defects of the table, each fixed the same day; the
configuration that takes the fix out is the record of each (below). The inductive invariant
`IndInv` of `AppTransport.tla` (with every part in) is checked by Apalache 0.63.0 for base, step
and implies at two sizes ("Apalache without the judge" below), and `AppTransportProof.tla` proves
with TLAPS, for every set of links and writers and every bound, that it holds initially, that
every step keeps it, that it implies the six safety invariants, and so `Spec => []IndInv`
(5,928 obligations, all proved, 2026-12-01). `AppTransportRefinement.tla` proves with TLAPS, for
every size as well, that the protocol refines the promise: `Spec => Refines` (2,556 obligations,
all proved, 2026-12-02). TLC checks the same refinement at the holding sizes.

## Files

| File | What it is |
|---|---|
| `AppTransportService.tla` | The promise: per link, the calls of the session's (open, send, close, drained) one at a time; a send offers the next bytes the program has not taken, and after a would-block none until a writable, unless one came during that send; a run handed in is taken whole or not at all and read in order; drained only after a refusal read down to half, and never once the close is called; a link the program said is gone is never closed on the program; no call after the link is released. Its sentences: `TakenInOrder`, `ReadInOrder`, `NothingAfterRelease`, `CloseOnlyWhenLetGo`. |
| `AppTransport.tla` | The protocol: the table (machine, send gate, the calls it counts out on each link, the close and drained it owes, the free rule), the host taking one due item at a time (closes before drained), the session's writers and reader, the program as environment. Refines the promise (`Refines`) and states `OffsetIsTaken`, `HandedIsGiven`, `OneCall`, `BlockedOwed`, `CloseOnce`, `NothingOnFreed`, and the progress `Unblocks`, `DrainedTold`, `Forgotten` under `LiveSpec`. |
| `AppTransport.cfg` | Holds: one stream link, two writers, 3 bytes each way, a bound of 2, two would-blocks, one writable not owed. |
| `AppTransport_datagram.cfg` | Holds: the same on a datagram link, whose send taken in part fails it. |
| `AppTransport_live.cfg` | Holds under `LiveSpec`: the three progress properties and `Refines`, at 2 bytes and one writer. |
| `AppTransport_two_links.cfg`, `AppTransport_two_links_live.cfg` | Hold, the second under `LiveSpec`: a stream link and a datagram link at once, one byte each way and one writer, so the host's order across links (every close before any drained, a link with a call out passed over) meets both; every invariant, the progress of each link whatever the other does, and `Refines`. |
| `AppTransport_without_*.cfg`, `AppTransport_counter_wraps.cfg` | One part taken out each; see below. |
| `AppTransportRefinement.tla` | The TLAPS proof of the refinement: `InitRefInv` and `StepRefInv` (`RefInv` is inductive given `IndInv`), `InitRef`, `StepRef` (one case per action: the mapped value of the action's link before and after, every other link's unchanged, lifted to the four mapped functions), `Refinement` (`Spec => S!Spec`) and `SpecRefines`. |
| `AppTransportProof.tla` | The TLAPS proof: `InitIndInv`, `StepIndInv` (one case per action, each split into the 35 typing conjuncts, the 8 global and the 36 per-link conjuncts), `IndInvSafe` and `SpecIndInv`. The three writer actions carry lemmas on how a ticket's change moves `OnLink`, `SendHeld`, `ProgramBusy` and `Busy`. |
| `apalache/AppTransportInductive.tla` | For manual runs outside the judge: the constants of two sizes (`ConstInit`, one stream link; `ConstInitWide`, a stream and a datagram link), `TypeOK` with every count bounded (`IndInvA`), and `Safety`, the six invariants `IndInv` implies. |
| `models.json` | The manifest (`"v": 1`). |

## Each part has a configuration that fails without it

| Part (constant) | What it keeps | Without it TLC finds | Promise |
|---|---|---|---|
| `SeeWritables` | a would-block heard after a writable that came during the send is retried | a writer parked although the program owes no writable (`BlockedOwed`): the link never sends again | broken (progress) |
| `ResumeAtOffset` | a partial send moves the writer's offset by what the program took | bytes offered again that the program took (`OffsetIsTaken`) | broken |
| `OneCallPerLink` | the table lets one call of the program's through on a link at a time, and next_due passes over a link with a call out | a send let through while the open the program reported up from inside it is still out (`OneCall`) | broken |
| `RefuseTakesNothing` | a run refused as full takes none of its bytes | bytes taken twice when the program hands the run in again (`HandedIsGiven`) | broken |
| `DrainedAtHalf` | a link read down to half of its bound after a refusal owes the program drained | the drained the promise owes never told (`Refines`) | broken |
| `NoCloseOnGone` | a link the program said is gone is let go without a close | the program's close called on a link it ended (`Refines`) | broken |
| `FreeWhenNoCallOut` | no row is freed while a call of the program's is out on it | a call out on a link whose handle is unknown (`NothingOnFreed`) | broken |
| `ReleaseOwesNoDrained` | a link the session lets go owes no drained | drained told after the close (`Refines`) | broken |
| `WritableMark = "counter"` | (taken out: a count of writables compared with the ticket's copy) | at `WrapAt = 2`, two writables during one send read as none (`BlockedOwed`) | broken (progress) |

## The defects the model found, fixed 2026-12-01

The table before the fix is the protocol with the last four rows taken out: it let a send through
while the program's open was out (the tokio engine's writer task runs beside the dial; the
cooperative engine's one drive thread does not reach it), freed the row of a closed link the
session let go while a call was out on it, handed a close out over a send that was out, told
drained after the close of a link the session let go, and kept the writables as a count of 2^64
that a ticket compared with its copy. The table now counts the calls it let through on each link
(`calls_out`: an open from `reserve_open` to `opened`, a send from `begin_send` to
`send_answered`, a close or a drained from `next_due` to `close_done` or `drained_done`), lets one
through at a time, frees no row with one out, clears the drained a released link owed, and marks a
writable that comes while a send is out. The tests of `app_link_table.rs` whose names say so turn
red on the table before the fix.

## The inductive invariant

`IndInv` is `TypeOK` and `IndRest`: eight conjuncts about the writers' tickets and the host
(`G1` to `G8`) and, for every link, thirty-six about that link (`LinkInv`, `L1` to `L36`).
Each step of `Next` keeps it, and it implies `OffsetIsTaken`, `HandedIsGiven`, `OneCall`,
`BlockedOwed`, `CloseOnce` and `NothingOnFreed`. The facts it adds to those six are what makes
it inductive: the calls the table counts out on a link are exactly the call the program has out
or the answer the table has not heard (`L1`, `L2`), at most one of them at a time (`L3` to
`L7`), a send's ticket ties the offsets to what the program took (`L11` to `L14`), nothing is
sent or handed in before the link is up (`L15`), and the close and the drained the table owes,
holds or has called each have one place at a time (`L18` to `L34`).

### Apalache without the judge

```sh
APALACHE=~/.local/apalache/0.63.0/bin/apalache-mc
S=$(mktemp -d)
cp docs/formal/app-transport/*.tla docs/formal/app-transport/apalache/*.tla "$S"/
cd "$S"
for size in ConstInit ConstInitWide; do
  "$APALACHE" check --cinit=$size --init=Init --inv=IndInvA --length=0 AppTransportInductive.tla
  "$APALACHE" check --cinit=$size --init=IndInvA --inv=IndInvA --length=1 AppTransportInductive.tla
  "$APALACHE" check --cinit=$size --init=IndInvA --inv=Safety --length=0 AppTransportInductive.tla
done
```

Each must end `EXITCODE: OK` (status 0; 12 is a violation). All six did on 2026-12-01.

### TLAPS

```sh
cd docs/formal/app-transport
tlapm --method smt --stretch 5 --threads 24 AppTransportProof.tla
```

It must end `[INFO]: All 5928 obligations proved.`; a first run without the `.tlacache` of an
earlier one takes about an hour on 24 threads. The refinement:

```sh
tlapm --method smt --stretch 5 --threads 24 AppTransportRefinement.tla
```

It must end `[INFO]: All 2556 obligations proved.` (about half an hour on 16 threads without a
cache). It extends `AppTransportProof.tla` and uses its theorems without checking them again. The proof assumes the constants' types and that
every part is in (`Assumptions`), as the holding configurations do; a configuration that takes a
part out is not covered by it, and is what the TLC runs above show failing.

The tlapm used is built from source (tlapm 1.6.0-pre at 8759f9cb): its release binary needs a
newer glibc than this machine's.

## The refinement

`Refines` is `S!Spec`, the promise under a mapping of the protocol's state: `AbsSt` (where
each link stands, `StOf`), `AbsCall` (the call of the session's out on it, `CallOf`),
`AbsCloseCalled` (its close was called) and `AbsDrainOwed` (a drained the table owes or the host
took and has not called); the other variables of the promise are the protocol's own. `StOf` and
`CallOf` are chains of IF: the first condition that holds names the value, as TLC evaluated the
CASE they were before, and a prover can read it.

The proof that each step of the protocol is a step of the promise needs, beyond `IndInv`, six
facts the promise's guards read (`RefInv`, `R1` to `R6` in `AppTransport.tla`): a drained the
host took is not on a link whose close was called; a send that ended a link is still out, or the
link left Open; the table's mark of a writable since the last send began and the promise's ghost
agree; a send out, or answered other than would-block, has seen no would-block; an open link whose
last send answered would-block with no send out saw a writable since; and while a send is out on a
link still Open, only that send's answer can have ended it. `StepRefInv` proves them inductive
given `IndInv`. Each action of the protocol is then one action of the promise on the same link,
or leaves the mapped state as it was:

| Protocol | Promise |
|---|---|
| `Reserve`, `Write`, `OpenCall`, `Connected`, `Writable`, `SessionRead`, `Hand` | `Reserve`, `Write`, `OpenBegin`, `Up`, `Writable`, `Read`, `Hand` (a `Hand` on a link not Open leaves it as it was) |
| `OpenHeard` | `Up` (answered up), `Gone` (refused), else unchanged |
| `BeginSend`, `ProgramSendReturns`, `SendAnswered` | `SendBegin`, `SendEnd`, `Gone` (an answer that ended an Open link) or unchanged |
| `ProgramOpenReturns`, `ProgramDrainedReturns`, `ProgramCloseReturns` | `OpenEnd`, `DrainedEnd`, `CloseEnd` |
| `ProgramClosed` | `Gone` (a link not let go), else unchanged |
| `Release` | `Release` (to closing, leaving or released) |
| `HostTakeClose`, `HostTakeDrained` | unchanged |
| `HostCall` | `CloseBegin` or `DrainedBegin` |

## Not modelled yet

Listeners and the links accepted on them, groups and their sources, the receive of a stream
across chunk boundaries, the remainder a writer that cannot wait hands over, the drive thread of
the application-driven mode (a call into the program only on the bound thread, and a step
refused inside a call). Each is a next configuration of this model.
