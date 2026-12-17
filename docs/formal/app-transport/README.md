# The program's transport: a TLA+ model for SCE's formal judge

A promise, a protocol that refines it, and their configurations, in the form of
`docs/formal/README.md` (SCE ADR 0115: a promise module at level 1, a protocol at level 2, a
configuration per part that must fail without it, progress with the fairness it stands on). The
model is of the contract of `zext_transport_t` (`crates/wz-capi-core/include/zext/transport.h`,
"the program's transport") as the table of a transport's links keeps it
(`crates/wz-session-core/src/app_link_table.rs`, the machine `sources/session/app_link.scxml`, the
host `crates/wz-session-core/src/app_transport.rs`), for every engine: both engines drive the same
table through the same host.

Status, 2026-12-02: every configuration here was run with TLC 1.7.4 and answered as
`models.json` declares. The model found four defects of the table, each fixed on 2026-12-01; the
configuration that takes the fix out is the record of each (below). The inductive invariant
`IndInv` of `AppTransport.tla` (with every part in), with `RefInv` and every count bounded
(`IndInvBounded`), is checked by Apalache for base, step and implies at four sizes, through the
manifest ("Apalache, by the judge" below). The
modules of `proof/` prove with TLAPS, for every set of links, listeners, accepted links and
writers and every bound, that `IndInv` holds initially, that every step keeps it and that it
implies the six safety invariants (`Spec => []IndInv`), and that the protocol refines the promise
(`Spec => Refines`), in 52 modules, each proved by its own run.
TLC checks the same refinement at the holding sizes.

## Files

| File | What it is |
|---|---|
| `AppTransportService.tla` | The promise: per link, the calls of the session's (open, send, close, drained) one at a time; a send offers the next bytes the program has not taken, and after a would-block none until a writable, unless one came during that send; a run handed in is taken whole or not at all and read in order; drained only after a refusal read down to half, and never once the close is called; a link the program said is gone is never closed on the program, and one the session let go first is closed once, also when the program says it is gone meanwhile; no call after the link is released. A listener carries nothing; a link the program accepts on a listener that is up is up from the start and never opened by the session, and a listener let go lets go the accepted links the session never took. Its sentences: `TakenInOrder`, `ReadInOrder`, `NothingAfterRelease`, `CloseOnlyWhenLetGo`, `AcceptedNeverOpened`, `ListenersCarryNothing`. |
| `AppTransport.tla` | The protocol: the table (machine, send gate, the calls it counts out on each link, the close and drained it owes, the free rule), the host taking one due item at a time (closes before drained), the session's writers and reader, listeners and the links accepted on them, the program as environment. Refines the promise (`Refines`) and states `OffsetIsTaken`, `HandedIsGiven`, `OneCall`, `BlockedOwed`, `CloseOnce`, `NothingOnFreed`, the action properties `OpenAnswerKept`, `CloseOwedByLetGo` and `CloseOwedUntilClosed`, and the progress `Unblocks`, `DrainedTold`, `Forgotten`, `AcceptedLetGo` under `LiveSpec`. |
| `AppTransport.cfg` | Holds: one stream link, two writers, 3 bytes each way, a bound of 2, two would-blocks, one writable not owed. |
| `AppTransport_datagram.cfg` | Holds: the same on a datagram link, whose send taken in part fails it. |
| `AppTransport_live.cfg` | Holds under `LiveSpec`: the three progress properties and `Refines`, at 2 bytes and one writer. |
| `AppTransport_accept.cfg`, `AppTransport_accept_datagram.cfg`, `AppTransport_accept_live.cfg` | Hold, the last under `LiveSpec`: a listener and a link the program accepts on it (a stream; the datagrams of one source on a datagram listener, whose send taken in part fails it); every invariant, `Refines`, and the progress properties with `AcceptedLetGo`. |
| `AppTransport_coop.cfg`, `AppTransport_coop_live.cfg` | Hold, the second under `LiveSpec`: the cooperative engine's writers (`Coop`), which hold what the program does not take in the link's remainder, lend its front run to one writer, and give it back by what was taken; every invariant with `OfferFromTaken` and `LentRowHeld`, the progress properties, and `Refines`. |
| `AppTransport_two_links.cfg`, `AppTransport_two_links_live.cfg` | Hold, the second under `LiveSpec`: a stream link and a datagram link at once, one byte each way and one writer, so the host's order across links (every close before any drained, a link with a call out passed over) meets both; every invariant, the progress of each link whatever the other does, and `Refines`. |
| `AppTransport_without_*.cfg`, `AppTransport_counter_wraps.cfg` | One part taken out each; see below. |
| `AppTransportEndCause.tla` | Why a link ended, over the table: the cause the table decides once, in the step that ends a link that carried, and what each reach of the session tells of the end (a read, a write, the link events listener's `DELETE`). A superposition on `AppTransport` (its variables guard no step of the table), so the proofs of `proof/` stand as they are. States `EndToldAsDecided`, `EndDecidedWhileHeld`, `DecidedOnEnd` and the action property `DecidedOnce`; "Why a link ended" below. |
| `AppTransportEndCause.cfg`, `AppTransportEndCause_datagram.cfg`, `AppTransportEndCause_coop.cfg`, `AppTransportEndCause_accept.cfg` | Hold: the bounds of `AppTransport.cfg`, `AppTransport_datagram.cfg`, `AppTransport_coop.cfg` and `AppTransport_accept.cfg`; every invariant of the table and of the cause, `DecidedOnce`, and `Refines`. |
| `AppTransportEndCause_without_end_by_event.cfg` | Fails: each reach picks its own cause (`EndToldAsDecided`). |
| `proof/` | The TLAPS proofs, one module per action for each step so that each is checked by a run of its own ("TLAPS" below). `AppTransportProofBase.tla`: what they assume (`Assumptions`, every part in). `AppTransportProofStep<Action>.tla`: the action keeps `IndInv`, split into the 37 typing conjuncts, the 12 global and the 43 per-link conjuncts; the three writer actions carry lemmas on how a ticket's change moves `OnLink`, `SendHeld`, `ProgramBusy` and `Busy`. `AppTransportProof.tla`: `InitIndInv`, `StepIndInv` from the actions' theorems, `IndInvSafe`, `SpecIndInv`. `AppTransportRefStep<Action>.tla`: the action keeps `RefInv`, and is a step of the promise or leaves the mapped state as it was. `AppTransportRefinement.tla`: `InitRefInv`, `StepRefInv`, `InitRef`, `StepRef`, `Refinement` (`Spec => S!Spec`) and `SpecRefines`. |
| `AppTransport_inductive.cfg`, `AppTransport_inductive_wide.cfg`, `AppTransport_inductive_accept.cfg`, `AppTransport_inductive_coop.cfg` | Not TLC runs: the four sizes at which Apalache checks `IndInvBounded` inductive, the bounds of `AppTransport.cfg`; a stream and a datagram link at those bounds; a listener and a link accepted on it; the cooperative engine's remainder. Strings where the TLC runs have model values, since the judge gives Apalache a configuration that gives `AcceptedOn` by a definition only beside values a module can name. |
| `AppTransport_inductive_without_*.cfg` | One part taken out each, at the constants of the TLC run of that part: the step of `IndInvBounded` fails. |
| `models.json` | The manifest (`"v": 1`). |

## Each part has a configuration that fails without it

| Part (constant) | What it keeps | Without it TLC finds | Promise |
|---|---|---|---|
| `SeeWritables` | a would-block heard after a writable that came during the send is retried | a writer parked although the program owes no writable (`BlockedOwed`); under `LiveSpec`, the link left blocked for good (`Unblocks`, a run of its own) | kept: the promise is of safety alone, and what is lost is progress |
| `ResumeAtOffset` | a partial send moves the writer's offset by what the program took | bytes offered again that the program took (`OffsetIsTaken`) | broken |
| `OneCallPerLink` | the table lets one call of the program's through on a link at a time, and next_due passes over a link with a call out | a send let through while the open the program reported up from inside it is still out (`OneCall`) | broken |
| `RefuseTakesNothing` | a run refused as full takes none of its bytes | bytes taken twice when the program hands the run in again (`HandedIsGiven`) | broken |
| `DrainedAtHalf` | a link read down to half of its bound after a refusal owes the program drained | the drained the promise owes never told (`Refines`); under `LiveSpec`, the program waiting for it for good (`DrainedTold`, a run of its own) | broken |
| `NoCloseOnGone` | a link the program said is gone is let go without a close | the program's close called on a link it ended (`Refines`); the link owing it from the step that lets it go (`CloseOwedByLetGo`, a run of its own) | broken |
| `FreeWhenNoCallOut` | no row is freed while a call of the program's is out on it | a call out on a link whose handle is unknown (`NothingOnFreed`) | broken |
| `ReleaseOwesNoDrained` | a link the session lets go owes no drained | drained told after the close (`Refines`) | broken |
| `AcceptOnlyOnUpListener` | the program's accept is taken only on a listener that is up (one opening is refused as not open, one closing or closed as closed) | a link accepted on a listener the session already let go, after the listener's accepted links were let go with it, waits for a take that never comes (`AcceptedLetGo`) | broken (progress) |
| `ReleaseAcceptedWithListener` | letting a listener go lets go, in the same step, every link accepted on it that the session never took (`close_accepted_of`) | those links stay held with no one to take them (`Refines`; `AcceptedLetGo`: each by a run of its own) | broken |
| `ListenerCarriesNothing` | bytes handed in on a listener are refused (`ZEXT_ERR_LINK_KIND`) | bytes taken on a link that carries none (`Refines`) | broken |
| `OneLender` | the front run of a remainder is lent to one writer at a time | a second writer lent the same run offers bytes the program already took (`OfferFromTaken`) | broken |
| `KeepLentRow` | no row is freed while a run of its remainder is lent | the row of a link that ended freed while a writer holds its run (`LentRowHeld`) | kept: the promise names no row, and the link has ended in both |
| `WritableMark = "counter"` | (taken out: a count of writables compared with the ticket's copy) | at `WrapAt = 2`, two writables during one send read as none (`BlockedOwed`) | kept: the promise is of safety alone, and what is lost is progress |
| `EndByEvent` (`AppTransportEndCause`) | every reach tells the cause the table decided for the link's end | the link up, the program closes it, and a write that meets the end tells a failure with no number where the read tells the peer's close (`EndToldAsDecided`) | kept: the service promise states no cause; zext.h's link event does |
| `DecideOnce` (`AppTransportEndCause`) | the cause is decided in the step that ends a link that carried, and in no step after it | the program's close of a link the peer closed deciding anew (`DecidedOnce`) | kept: a superposition |
| `DecideAtEnd` (`AppTransportEndCause`) | a step decides only when it ends the link | a send answered on a link it leaves up deciding a cause (`DecidedOnEnd`) | kept: a superposition |
| `EveryEndDecides` (`AppTransportEndCause`) | every step that ends a link decides | an open the program refused ending its link with no cause (`EndDecidedWhileHeld`) | kept: a superposition |

`AppTransportEndCause` checks the invariants of the table too, so each part of the table whose
run shows one of them fail has a run of its own over the causes
(`AppTransportEndCause_without_<part>.cfg`, the same eight parts: `SeeWritables`,
`ResumeAtOffset`, `OneCallPerLink`, `RefuseTakesNothing`, `FreeWhenNoCallOut`, `OneLender`,
`KeepLentRow`, and `DrainedAtHalf` for `Refines`), which fails the same way.

## Each check has a run that fails it

SCE's judge refuses a check no run shows can fail. Where no part of the protocol is what keeps a
check, its run puts a mutant in place of one step (the "Mutants" of `AppTransport.tla` and
`AppTransportEndCause.tla`, TLC's `<-` in the configuration), declared `against` it; the modules
of `proof/` and the inductive runs read none of them.

| Check | Run | What it puts in place | Promise |
|---|---|---|---|
| `TypeOK` | `AppTransport_mutant_writables_over_wrap.cfg`, `AppTransportEndCause_mutant_writables_over_wrap.cfg` | `WritableOverWrap` for `Writable`: the counter of writables wraps one past its modulus (`WrapAt = 2`) | kept: the mapping reads no counter |
| `TypeEC` | `AppTransportEndCause_mutant_unnamed_cause.cfg` | `DecideUnnamed` for `Decide`: an end recorded with a cause no reach names | kept: a superposition |
| `CloseOnce` | `AppTransport_without_one_call_per_link_mutant_close_kept_due.cfg`, `AppTransportEndCause_without_one_call_per_link_mutant_close_kept_due.cfg` | `HostTakeCloseKeepsDue` for `HostTakeClose` (next_due leaves a close it handed out due), with `OneCallPerLink` out | broken |
| `Forgotten` | `AppTransport_live_without_fairness.cfg` | nothing: `Spec`, without the fairness of `LiveSpec` | kept: the promise is of safety |
| `OpenAnswerKept` | `AppTransport_mutant_end_forgets_up.cfg` | `ProgramClosedForgetsUp` for `ProgramClosed`: an end that forgets whether the link came up, as a table with one closed state | kept: the mapping reads an ended link alike whether it came up |
| `CloseOwedByLetGo` | `AppTransport_without_no_close_on_gone_owed.cfg` | nothing: the part `NoCloseOnGone` out | broken |
| `CloseOwedUntilClosed` | `AppTransport_mutant_end_takes_back_close.cfg` | `ProgramClosedTakesBackClose` for `ProgramClosed`: an end told while the session is letting the link go takes back the close the link owes | broken |

`CloseOnce` is kept twice: next_due marks a close taken when it hands it out, and with
`OneCallPerLink` it passes over a link with a call out. With either alone taken out TLC finds no
violation to the end at `AppTransport.cfg`'s bounds (without `OneCallPerLink`, 144,126 distinct
states; the mutant alone, 74,586); with both, a close is asked twice in a trace of a few steps.

## An open answered the same however late it is asked (2026-12-12)

A link that ends keeps whether it came up first: the machine has two states for each end, Closing
and Closed for a link that came up, Withdrawing and Refused for one that never did
(`sources/session/app_link.scxml`). The table answers an open the session waits on by them
(`poll_open`, `OpenAnswer`): up for a link that came up, whatever ended it since, so its reads
meet that end; refused for one that never came up. With one closed state, a link the program
reported up and then said is gone answered its open refused, and a session that asked after the
end read a dial that came up as one the other end did not take, where a session that asked before
it read the link up and its end in the handshake: the answer depended on when the session looked.
`OpenAnswerKept` states that an answer once given stays; `AppTransport_mutant_end_forgets_up.cfg`
puts the one closed state back and fails it. The runs that hold check it beside `Refines`. The
52 modules of `proof/` prove with the new states. Seven needed their cells split for it
(2026-12-16: `ProgramClosed`, `Release` and `SendAnswered` of both proofs, and the refinement's
`CoopSendAnswered`): a cell that cites only what it reads has to cite `Gone`, `Ended` or `EndOf`
too where it reads a set of states by name. In those seven no obligation needs more than a tenth of
the budget (below); the work of the others was not counted again.

## Who closes a link both sides end (2026-12-14)

A link ends from either side, and the two ends can cross. `HANDLES` of `transport.h` says who
closes it: the session calls no close for a link whose end it heard before it let the link go, and
closes every other link exactly once, also one whose end the program tells while the session is
already letting it go. `CloseOnce` says at most once and `NoCloseOnGone` is about the first case; two action
properties say the rest, by the state the program's word meets:

| State when the program tells the end | In the table | Close |
|---|---|---|
| held (Opening, Open, Blocked) | Refused or Closed, not released; owes nothing when let go | none |
| being let go, its close due, taken by the host or out (Withdrawing, Closing) | Refused or Closed, released; `CloseOwed` as it was | once |
| ended already | refused as closed, changes nothing | as settled before |

`CloseOwedByLetGo` says a close comes to be owed in exactly one step, the one that lets go a link
the table has not heard the end of. `CloseOwedUntilClosed` says it stays owed until the program's
close returns. With `CloseOnce` and, under `LiveSpec`, `Forgotten`, a link let go before its end
was heard is closed once and then forgotten.

What draws the line is the table hearing the end. A program that answers a send closed has told the
end, but until the session hears the answer (`SendAnswered`) the link can still be let go, and it is
then closed. So a program that ends links by itself cannot tell from its own side that no close
will come: its close has to be harmless on a link it already freed, which it can be, since a handle
is never used again.

The checks read variables the table already had, so no step, no variable and no conjunct of
`IndInv` or `RefInv` changed, and the modules of `proof/` stand as they are. Each check has a run
that fails it (the table above); the mutant differs from the protocol only at the crossing itself, a
link let go, its close due, and the program's word taking it back.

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

## Why a link ended (2026-12-02)

`AppTransportEndCause.tla` adds to the table the cause of each link's end, as
`AppLinkTable::end_cause` keeps it. The step that ends a link that carried (Opening, Open or
Blocked, left for Closing or Closed) decides the cause, once (`Decide`): the program's close
(`ProgramClosed`), an open it refused (`OpenHeard`) and a send it answered closed as the peer's
close; a send it failed, or a datagram it cut short, as a failure with no number; a close the
program made with a cause (`zext_transport_failed`, which states the cause and closes in one step)
as that cause. The session's own close (`Release`) decides none: no reach of a link the session let
go reads the table. Every other step of `Next` decides nothing (`NotEnding`), and
`EndDecidedWhileHeld` is the check that no step that ends a link was left out of `Ending`.

The reaches are steps of the session that change nothing of the table: a read that meets the end
once the bytes the table took are read (`ReadEnd`), a write that meets it (`WriteEnd`), and the
link events listener's `DELETE` (`ListenerEnd`), told the cause the session's loss of the link was
first noted with (`first`, the link's `FirstError`). They reach only a link that was up and that
the session holds and has not let go (`Meets`). `EndToldAsDecided` says every read and write tells
the decided cause and the listener hears it; `DecidedOnce` says a decided cause is never decided
again.

Without `EndByEvent` each reach picks its own, as a stream's did before 2026-12-02: the read the
peer's close, the write a failure with no number, a stated cause by both. TLC finds, in a trace of nine
states, the link up, the program's close, and a write that meets the end telling a failure: the order in
which a session's link events listener was told 255 for a link its peer closed. Run with TLC 1.7.4
on 2026-12-02 (exit 0 holds, 12 an invariant violated):

| Configuration | Exit | Distinct states | Found |
|---|---|---|---|
| `AppTransportEndCause.cfg` | 0 | 602841 | no violation |
| `AppTransportEndCause_datagram.cfg` | 0 | 581625 | no violation |
| `AppTransportEndCause_coop.cfg` | 0 | 116548 | no violation |
| `AppTransportEndCause_accept.cfg` | 0 | 319848 | no violation |
| `AppTransportEndCause_without_end_by_event.cfg` | 12 | 610 | `EndToldAsDecided` |

The causes are not in `IndInv` or the TLAPS proofs: the module is checked by TLC at these bounds.

## The inductive invariant

`IndInv` is `TypeOK` and `IndRest`: eight conjuncts about the writers' tickets and the host
(`G1` to `G8`) and, for every link, forty-three about that link (`LinkInv`, `L1` to `L43`).
Each step of `Next` keeps it, and it implies `OffsetIsTaken`, `HandedIsGiven`, `OneCall`,
`BlockedOwed`, `CloseOnce` and `NothingOnFreed`. The facts it adds to those six are what makes
it inductive: the calls the table counts out on a link are exactly the call the program has out
or the answer the table has not heard (`L1`, `L2`), at most one of them at a time (`L3` to
`L7`), a send's ticket ties the offsets to what the program took (`L11` to `L14`), nothing is
sent or handed in before the link is up (`L15`), and the close and the drained the table owes,
holds or has called each have one place at a time (`L18` to `L34`), and a link accepted and
not yet taken holds nothing of the session's on a listener the session holds (`L37` to `L39`).

### Apalache, by the judge

`models.json` declares `IndInvBounded` an inductive invariant of `AppTransport` (`inductive`, SCE
ADR 0115 D3): `IndInv` and `RefInv` with `TypeOKBounded` in place of `TypeOK`, which says `Nat`
where the solver needs a finite set. At the constants of each `AppTransport_inductive*.cfg` the
judge has Apalache check that `Init` implies it (base), that a step of `Next` from every state
that satisfies it keeps it (step), and that it implies the eight safety invariants the holding runs
check (implies): for every length of execution at those constants, not only the states TLC
reaches. Layer FM runs them with the rest of the manifest; `sce-codegen formal models --manifest
docs/formal/app-transport/models.json --only AppTransport` runs this module's alone.

Each part whose TLC run finds a safety invariant violated (`SeeWritables`, `ResumeAtOffset`,
`OneCallPerLink`, `RefuseTakesNothing`, `FreeWhenNoCallOut`, `OneLender`, `KeepLentRow`) has a
run that takes it out and whose step must fail: no clause of `IndInvBounded` reads a part, `Init`
satisfies it, and TLC reaches a state that violates an invariant it implies, so some step from a
state that satisfies it leaves it. The parts whose runs find only `Refines` or a progress property
violated have no such run; that failure is TLC's to show.

Run by hand before the judge ran them, base, step and implies held at the first three sizes on
2026-12-02 (Apalache 0.63.0, nine runs).

### TLAPS

```sh
bx --command tlaps-proofs              # every module, on a machine that holds the prover
python3 scripts/lib/tlaps_proofs.py --module AppTransportRefStepConnected   # one, where it is held
bx --explain-versions --tool tlaps     # the prover each machine holds
```

The prover is the TLAPS of SCE's toolchain (`tlaps` in `vendor/sce/sce-build/src/formal/toolchain.json`),
built by SCE's installer at `~/.local/tlaps/<version>` (`[platform.linux.tools.tlaps]` of bx.toml).
`scripts/lib/tlaps_proofs.py` takes it and the z3 of its build from that place alone, never a
`tlapm` or `z3` on PATH, which no pin names; where it is absent the run gives no verdict. It runs
each module that states a theorem on its own, two at a time with four threads each, in a copy of
the modules, so tlapm's cache stays out of the checkout, and prints where each module's output is.

Every module must end `[INFO]: All N obligations proved.`: the 25 step modules of `IndInv` and
`AppTransportProof.tla`, and the 25 step modules of the refinement and `AppTransportRefinement.tla`.
A module that extends another uses that module's theorems without checking them
again, so each module is checked by its own run; one file of every step would spend most of an
hour in tlapm's single-threaded preprocessing before it proved anything. Six runs at once beside
other work once ran a 32 GB machine out of memory, so the runs in parallel are few. The proofs assume the
constants' types and that every part is in (`Assumptions`), as the holding configurations do; a
configuration that takes a part out is not covered by them, and is what the TLC runs above show
failing.

**The budget is z3's count of steps, not a clock.** Each module says `USE SMTT("r10")` after its
`EXTENDS`: each SMT obligation of the module runs with z3's resource limit at 10 x 3,000,000 =
30,000,000 (`rlimit`, the count z3 reports as `rlimit-count`) and with no wall-clock timeout. An
obligation then proves or fails the same on a loaded machine as on an idle one, and `--stretch`
changes nothing. A `USE` is not carried through `EXTENDS`, so every module states its own. With the
budget goes a rule: no obligation needs more than 3,000,000, a tenth of the budget, so that a
change of z3 or of the order of the hypotheses has room before it fails. A cell that needs more
is narrowed, not given a larger budget: it cites only the definitions it reads (the action, the
conjunct, the parts of `TypeOK` and of the invariant its step uses), and a cell that still needs
more is split into `<3>`/`<4>` steps, the action's frame first and then each case. Counting each
obligation's work, with the pinned z3 as the solver and its statistics logged:

```sh
python3 scripts/lib/tlaps_proofs.py --measure --module M
```

It prints the three largest of each module with the step each comes from ("line N" of M.tla), and
fails a module one of whose obligations needs more than a tenth of the budget the module declares,
or that declares none.

Measured 2026-12-10, one run at a time: the 52 modules prove 14,883 obligations, and the largest
needs 2,980,098 (`AppTransportProofStepCoopSendAnswered.tla`); before the cells were narrowed,
`G5'` of `BeginSend` needed 27,816,998 and `R5'` of the refinement's `Connected` ran out of the
budget.

The prover is built from source, at the commit the pin names (tlapm 1.6.0-pre at 8759f9cb): its
release binary needs a newer glibc than this machine's.

No gate runs these proofs yet. SCE's judge of theorems (`sce-codegen formal theorems`, SCE ADR
0179) proves only the skeleton it prints from a `theorems` entry of the manifest, one cell per
named part of the invariant, and judges no module written by hand; the per-link parts, the typing
cells and the deterministic budget these modules use have no form in it yet, which
`docs/sce-proposals/formal-theorems-parts-over-a-set-and-a-budget.md` asks SCE for.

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
| `Release` | `Release` (to closing, leaving or released; a listener with the links accepted on it that the session never took) |
| `Accept`, `TakeAccept` | `Accept`, `Take` |
| `HostTakeClose`, `HostTakeDrained` | unchanged |
| `HostCall` | `CloseBegin` or `DrainedBegin` |

## Listeners, accepted links and groups

A listener (`Listeners`) is opened like any link and carries nothing itself: the session writes and
sends nothing on it, and bytes the program hands in on it are refused. On a listener that is up the
program accepts a link (`Accepts`, each on its listener `AcceptedOn`), which is up from the start,
is never opened by the session, and waits until the session takes it (`waiting`, the table's
`accepted_by`). Letting a listener go lets go, in the same step, every link accepted on it that the
session never took. The promise states the same with `Accept`, `Take` and a `Release` that lets
a listener's untaken links go with it; `AcceptedNeverOpened` and `ListenersCarryNothing` are
among its sentences, and `AcceptedLetGo` is the protocol's progress for them.

A stream listener and a datagram listener differ only in what the accepted link carries (a stream,
or the datagrams of one source), which is `Datagram`. A group is a datagram link whose datagrams
each carry the locator they came from; the model counts bytes and carries no locator, and a
datagram handed in without one is refused with nothing taken, a step that changes nothing.

## The remainder of the cooperative engine

With `Coop` a writer does not keep its own offset: the bytes the program does not take wait in the
link's remainder, a writer is lent its front run (`Lend`, from `s`, the remainder's start), offers it
(`CoopBeginSend`), the table hears the answer (`CoopSendAnswered`), and the run comes back by what
the program took (`GiveBack`). `OnLink` names a send out to the program or back from it; `Lends`
also names a lent run and one heard and not yet given back (`G9` to `G12`, `L40` to `L43`).

## Moving the proofs onto the judge's declared theorems

A design note, 2026-12-10: whether the modules of `proof/` can become a `theorems` entry of SCE's
formal judge (SCE ADR 0179: the judge generates one module per action from a declared invariant,
assumptions and lemmas, runs tlapm on each, refuses an `OMITTED` or an `AXIOM`, and records the
count of obligations proved), read against the SCE revision wz pins (`vendor/sce`,
`sce-build/src/formal/theorems.rs`, `tlaps_skeleton.rs`, `tlaps.rs`). Not built.

**What maps as it is.** `Assumptions` of `AppTransportProofBase.tla` is the one assumptions
module (`assumptions`, its fact `Assumptions`), and no module holds an `AXIOM` or an `OMITTED`.
`Next` is a disjunction of named actions with their parameter sets (`actions`), the
mapping `StOf` / `CallOf` is the chain of `IF` the skeleton's printer wants, `UNCHANGED` is a flat
tuple, and the module per action, its `THEOREM Step<A> == ASSUME Inv, NEW .., A(..) PROVE Inv'` and
the top module's case split of `Next` are the skeleton's own shape (ADR 0179 was measured on these
modules).

**What the skeleton cannot say yet.** Each needs a form of the skeleton or a lemma module, and is
what moving would ask of SCE or of us:

1. *Parts below the top.* `IndInv == TypeOK /\ IndRest`, and `IndRest` is `G1 .. G12` and one part
   `\A l \in Links : LinkInv(l)` of forty-three. The skeleton proves `TypeOK'` as one cell and each
   declared part as one cell with one `BY`: here that is one obligation for the thirty-seven typing
   conjuncts and one for all forty-three per-link conjuncts, the shape that did not finish. The
   proofs need the type invariant's parts (`TV1 .. TV37`) and a part quantified over a set
   (`\A l \in Links : Lk(l)`, its cell opened by `NEW j \in Links`) as forms of the entry, or the
   invariant restated as fifty-five flat parts and `TypeOK` as thirty-seven (the same predicate;
   TLC and Apalache read `IndInv`).
2. *The facts of an action.* Each step module first derives what the action does to the tickets
   (`<1>p` .. `<1>uc` of `AppTransportProofStepBeginSend.tla`: the new ticket, how `OnLink`,
   `SendHeld`, `ProgramBusy` and `Busy` move), with a `PICK` of the action's choice. A cell's hint
   is a list of facts and definitions, so these become lemmas of a lemma module, stated without the
   `PICK` (`tk'[w].n` for `n`), e.g. `LEMMA BeginSendTickets == ASSUME IndInv, NEW w \in Writers,
   NEW l \in Links, BeginSend(w, l) PROVE \A v \in Writers : tk'[v] = ..`, cited by the cells.
3. *A cell with a case split.* A cell whose proof is `<3>`/`<4>` steps (`L13'` of
   `SendAnswered`, `L22'` of `Release`) is one lemma each, the cell's hint naming it; the skeleton
   prints no sub-steps.
4. *The refinement.* ADR 0179 proves the refinement with the theorem's own invariant; here the
   step simulation assumes `IndInv /\ RefInv`, so `R1 .. R6` become parts of the invariant (one
   `theorems` entry, `IndInv` and `RefInv` together) or a second entry whose invariant is both.
   Each action's step of the promise (the table "The refinement") is a case split by the action's
   branches, which is again a lemma per action named by `hints.refinement.actions`.
5. *The budget.* The runner calls tlapm with its defaults (`--toolbox 0 0 --nofp --threads n`),
   that is a five-second wall-clock timeout per obligation, and reads a `timeout` as failed: the
   verdict would depend on the machine's load, as ours did. The skeleton's printer should write the
   budget as these modules do, `USE SMTT("rN")` in each module it prints with `N` from the entry,
   so the verdict is deterministic and the budget is in the discharge key with the text; until it
   does, the lemma modules of the person carry it for their own cells only.
6. *The models' own `ASSUME`.* `AppTransport.tla` (line 113) and `AppTransportService.tla` (line
   76) each state the constants' types in an `ASSUME`, which TLC checks. The judge refuses an
   `ASSUME` outside the assumptions module (ADR 0179 D4, `formal/proof-unsound`), so they are named
   as the theorem's assumptions too, or moved into one module both models extend.

**The order, if it is taken.** (a) Ask SCE for 1 and 5 (the forms of the entry and the printed
budget; 2, 3, 4 and 6 need nothing of SCE); (b) write the lemma modules of 2 and 3 beside `proof/` and keep
the hand-written modules proving until the generated skeleton proves the same theorems; (c) the
`theorems` entry in `models.json` with its recorded count, `IndInv` first and the refinement
second, and `proof/`'s step modules removed in the same change. What it buys: the fifty step
modules become generated, cannot drift from `Next`, and a cell's default proof cites only
`DEF A, Ci, TypeOK`, the minimal context these modules now write by hand where it mattered.

## Not modelled yet

The drive thread of the application-driven mode (a call into the program only on the bound thread,
and a step refused inside a call). It is the next configuration of this model.
