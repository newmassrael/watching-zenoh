# Formal models of wz: the promises are written here, and SCE's judge checks them

Status, 2026-12-08: every manifest here is judged by the judge of the SCE revision wz pins, `sce-codegen formal models --manifest`, in Layer FM, once a night (nightly.yml, `formal-models`; section 6). Its refusals of the declarations and how each is met are section 7.

wz is to be generated from SCE documents for Rust and C, and checked with TLA+ as SCE ADR 0115 lays
out (`vendor/sce/docs/adr/0115-*.md`): a promise module (level 1) says what a user may rely on, a
protocol model refines it (level 2), each part of the protocol has a configuration that takes it
out and must fail, and progress is stated with the fairness it stands on. Levels 4 and 5 (a model
generated from a document, a recorded run read against it) are SCE's to build; wz writes the
promises those levels will be held to.

## 1. What is here

| File | Level | What it says |
|---|---|---|
| `QueryFinalService.tla` | 1, promise | A query that reached a session is refused whole (no callback ran, nothing sent, not even a Final) or answered: each queryable's callback at most once, replies only after a callback ran, then exactly one Final and nothing after it |
| `QueryFinals.tla` | 2, protocol | How the session keeps that promise: the table of held Finals (`FinalHolds`, `crates/wz-session-core/src/query_plane.rs`), the Final the dispatch owes, a query a program keeps, the own get's row. `Refines` checks it against the promise |
| `QueryFinals*.cfg` | bounded exploration | Two queries (one in the two live runs), two queryables, one row; one configuration per part taken out |
| `ResetOnceService.tla` | 1, promise | A peer's reset ends its session only when its generation is later than every one that ended a session of that peer; a retransmission or an older reset ends nothing and is a duplicate of the last; a peer is refused for want of room only when none of its resets was taken |
| `ResetGenerations.tla` | 2, protocol | How a node keeps it: the table of reset generations (`sources/algorithms/take_generation.scxml`, `crates/wz-session-core/src/reset_generations.rs`), which both profiles run. `Refines` checks it against the promise |
| `ResetGenerations*.cfg` | bounded exploration | Two peers, generations 0 to 2, a table of one; one configuration per part taken out |
| `SecondLinkService.tla` | 1, promise | Two nodes that dial each other at once: each link carries or is closed before it carried anything, at most one carries, and once both are decided one does |
| `SecondLinks.tla` | 2, protocol | The two nodes' link books (S1 55): the initiator's and the acceptor's reservations, the initiator's confirmation, the zid rule. `Refines` checks it against the promise |
| `FaceCollisionService.tla` | 1, promise | The faces a loop holds to one node: at most one, and the routing graph holds a link to the node exactly while one is held |
| `FaceCollisions.tla` | 2, protocol | The tokio loop's collision tables (S4 26): a kept link parked behind the face it replaces until that face's departure is processed, a third link refused meanwhile |
| `SecondLinks*.cfg`, `FaceCollisions*.cfg` | bounded exploration | Two crossing links, every order of their six steps; three links to one node, each kept or refused |
| `E2eCounterService.tla` | 1, promise | A receiver of one stream of end-to-end protected frames judges each frame by what it is: the baseline's message again a repetition, 1 to `max_gap` messages on in range with the exact count of messages lost, further on out of range; a message the sender refused is never counted as lost |
| `E2eCounters.tla` | 2, protocol | How the two ends keep it: the sender's counter and its rollover (`sources/algorithms/counter_after.scxml`), and the receiver's step and verdict (`e2e_counter_step`, `e2e_counter_verdict`). `Refines` checks it against the promise |
| `E2eCounters*.cfg` | bounded exploration | A two-bit counter made with 1, nine messages (twice round the ring), a gap of two, under `Wrap` and under `Refuse`; one configuration per part taken out |
| `FragmentPacingService.tla` | 1, promise | A paced writer's fragments: at most `Burst` in a row each less than `Gap` after the one before, none delayed past the gap after the last write, a datagram that is not a fragment never delayed, and `Burst` fragments let through between two waits |
| `FragmentPacing.tla` | 2, protocol | The pacer (S1 29): the rule `sources/algorithms/fragment_pacing_wait.scxml`, its run taken and given back. `Refines` checks it against the promise |
| `FragmentPacing*.cfg` | bounded exploration | A burst of two, a gap of three, six datagrams of either kind over five ticks; one configuration per part taken out |
| `ApiService.tla` | 1, promise | What a program written to the zenoh API may rely on of one session, every preset keeping it: declarations on an open session ended by its close, no callback of what is gone, a sample given on a key it intersects once and in its publisher's and channel's order with no reliable BLOCK one skipped while the link holds, a get's sent replies and its one end, liveliness tellings that alternate and tell no death of a token alive while the link holds; no mechanism, nothing taken as given |
| `PicoApiService.tla` | 2, protocol | `Refines` checks it against `ApiService`, each part needed for that. What a program written to zenoh-pico's API may rely on: a session opened and closed, declarations and their undeclaration, the samples a put or a delete delivers by reliability and congestion control, a get's replies and its one end (`QueryFinalService` instantiated whole as the queryable's clause), what a liveliness subscriber is told; the network's faults as environment |
| `PicoApiService*.cfg` | bounded exploration | One of each over one session; three samples of one publisher on two keys in every class; two tokens and two liveliness subscribers; two gets reaching two queryables; one configuration per assumption taken out |
| `WzApiService.tla` | 2, protocol | wz's API promise: every clause of `PicoApiService` and DELIVERED, a reliable BLOCK sample reaching every subscriber known at its put before the next settle (`DeliveredBySettle`), which zenoh-pico does not keep; `WzRefines` checks `ApiService` with DELIVERED beside it, `RefinesPico` that it is a promise of the preset's too |
| `WzApi.tla` | 2, composition | One session of wz's C API whole: `EntityLifecycleService` (the life, at the grain of a call's begin and return on threads) and `WzApiService` (the data) joined at the calls they share; `ApiRefines` checks `WzRefines` with the life beside it, `RefinesData` and `RefinesLife` every behaviour is one of each |
| `WzApiService*.cfg`, `WzApi*.cfg` | bounded exploration | The samples run of `PicoApiService` under the settle, and its run without `TimelyLink`; two threads over a publisher and a subscriber, a get and a queryable, a token and a liveliness subscriber |
| `api-trace/` | 5, a run of the code | `TraceWzApi.tla`, the trace validation of a run of the pico C ABI the `api-trace` door recorded against `WzApi`, its checker `scripts/lib/api_trace_check.py`, and the traces its selftest judges; its README says what is recorded, how a run is projected on each session, and what a trace cannot say |
| `conn-events/` | 1 and 2, with its own manifest | `ConnEventsService` (what a connectivity listener of a pico C ABI session may rely on: an attach for every face attached when it registers, then every change of each place in order, none twice) and `ConnEvents` (two slots a place, one sequence, one deliverer, the registration's history), their configurations and `conn-events/models.json`, and the inductive invariant `IndInv` Apalache checks at three sizes (`apalache/` holds its obligations for manual runs, outside the judge); its README says what each part keeps |
| `app-transport/` | 1 and 2, with its own manifest | `AppTransportService` (what a program that supplies a session's transport and the session may rely on: one call of the session's at a time on a link, the next bytes offered in order, a run handed in taken whole or not at all, drained only before the close, no close on a link the program ended, no call after release) and `AppTransport` (the table of a transport's links, the host, the writers and reader, the program as environment), their configurations and `app-transport/models.json`; its README says what each part keeps and the four defects of the table the model found, fixed 2026-12-01; the inductive invariant `IndInvBounded` Apalache checks at four sizes |
| `transfer/` | 1 and 2, with its own manifest | `TransferService` (what the programs on the two ends of a transfer protocol may rely on: a message handed over whole at most once and never after its sender was told it is not there, released only of a message handed over) and `TransferProtocol` (the transfer endpoint's receiving place and one receiver's part of a message sent, an endpoint made again whose ids start over, a network that loses and reorders), their configurations and `transfer/models.json`; its README says how each clock is written as the condition the lease contract gives, and what each part keeps |
| `deliveries/` | 2, protocol, with its own manifest | `StandingDeliveries` (how a session's deliveries hold a let-go deferred behind every call in flight while the read task's thread stands, a hand-out of its taking the owner's place uncounted where it is free and parking by letting it go: no let-go run while a call in flight at its deferral runs, each run once and with no lock held, a let-go linked never left without a call in flight or a payer on its way, every one run under fairness), its configurations and `deliveries/models.json`; its README says what each part keeps |
| `transport/` | 4, generated, with its own manifest | The proposed transport chart's model as SCE writes it, and the contract modules of its two seams (`transport_seam`, stacked on SCE's `link_tx`, and `session_seam`); its README says what each run checks, the bounds and why they suffice |
| `DeclarationReplicaService.tla` | 1, promise | What a peer reached through a face or a group may rely on of a session's declarations: told the state once while its destination is up, then every change of a row its link set admits; with the exclusion switch, a told peer holds exactly that state and never an entity without its key expression |
| `DeclarationReplicas.tla` | 2, protocol | How the session keeps it (`docs/design/d4-declarations-once.md`): one fan-out over the destinations the admit predicate passes, one transfer when a destination comes up, a refusing destination excluded under the switch. `Refines` checks it against the promise |
| `DeclarationReplicas*.cfg` | bounded exploration | Two destinations, one key expression, two entities (one limited to one destination), five operations; one configuration per part taken out |
| `EntityLifecycleService.tla` | 1, promise | What a C program of the zenoh-pico preset may rely on of the life of what it declares, calls made from several threads and from inside a callback: no callback after an end returned, each closure dropped once after its last call, an undeclaration or a close inside a callback that returns, and the answer of each refused call (OK, CLOSED, UNKNOWN) |
| `EntityLifecycles.tla` | 2, protocol | How the target structure of `docs/c-abi-architecture.md` keeps it: one door of the sans-I/O core that takes each end once, the core's outputs only for live rows, the row's latch of calls, the drop at its last release, the close as an ask answered later. `Refines` checks it against the promise |
| `EntityLifecycles*.cfg` | bounded exploration | Two threads, a subscriber and a get, calls nested two deep; the handles' answers on one thread with a publisher; the form that waits inside a callback with two subscribers; one configuration per part taken out |
| `TimeBaseService.tla` | 1, promise | What a reader of a program's time base may rely on: a reading through a reference of a lease that stands at its return gives the program's time at some instant of it, or the latest time a reading of the lease gave, whichever is later, so the readings of a lease never go back; one through a lease that ended gives Top, past every deadline, and reads no program; the last hold of a lease goes only when no reading of it is open, the reader's contract |
| `TimeBaseHolds.tla` | 2, protocol | How the time base and a session keep it (`crates/wz-node-time/src/time_base.rs`, `crates/wz-capi-coop/src/engine/open.rs`): the epoch a reading loads, the mark it raises, the holds' count and the last drop's retirement, the engine each reading thread holds, the word's watch let go of after every part of the session's state. `Refines` checks it against the promise |
| `TimeBaseHolds*.cfg` | bounded exploration | Two reading threads, the close of the state and a copy read late, times 0 to 2, two leases one after another; one configuration per part taken out |
| `unit-memory.json` | record | What each unit of Layer FM was measured to hold, written by `scripts/formal/unit_memory.py` and by no hand (section 6) |
| `models.json` | manifest | Every module and configuration, in the format of SCE's `schemas/sce-formal-models.v1.schema.json` (`"v": 1`, no tool pin) |

## 2. Each part of the query's Final has a configuration that fails without it

The mechanism is S7 13 of `docs/zenoh-logic-as-sce-kinds.md` (W16): the table of held
`ResponseFinal`s, bounded by `MAX_PENDING_FINALS` since 2026-11-22. It is chosen because it is
to move into an SCE document (`map<record:FinalKey, record:FinalHold>[N]`), its order of a
reply and a Final runs across threads, and both upstream presets state the same promise: zenoh
sends the Final when the last `Query` is dropped, zenoh-pico when the last reference to its query
is dropped, and sends nothing for a query it cannot build (the citations are in the module's
head).

| Part (constant) | What it keeps | Without it TLC is to find | Promise |
|---|---|---|---|
| `Hold` | the Final waits for the last hold | a reply after the Final (`NothingAfterFinal`) | broken |
| `ReplyKeeps` | a reply to a kept query holds a keep of its own | a reply after the Final, the program letting go from another thread | broken |
| `Sticky` | a query refused at one queryable stays refused in its dispatch | a refused query whose callback ran (`RefusedSilent`), a row having come free meanwhile | broken |
| `OweRefused` | a refused query is sent no Final | a refused query sent a Final (`RefusedSilent`) | kept |
| `RefuseFull` | a query with no row left is refused before its callback | a table past its rows (`Bounded`) | kept |
| `GiveBack` | a hold whose call was not begun is given back | a state from which no query's row can be freed (`NoRowHeld`, D9) | kept |

`Ends` (every query that arrived is answered or refused) holds under `LiveSpec` and fails
without its fairness (`QueryFinals_live_without_fairness.cfg`).

Not modelled: a query's link lost, under which nothing is sent (`query_plane.rs` lines 32-37); a
second keep of a kept query; the own get's answers, of which only its row is modelled.

## 2a. Each part of the reset's duplicate suppression has a configuration that fails without it

The mechanism is S5 M5 and S2 30 of `docs/zenoh-logic-as-sce-kinds.md` (section 7.1): the table
of reset generations, whose rule is the SCE algorithm `take_generation`, run by the heap profile
over a map in `Heap` storage (S2 30); the fixed-memory profile's connect manager keeps the same rule
over its own table (S5 M5), so the model is of both. Neither upstream preset has a lifecycle reset; the promise is that of at-most-once
calls (Birrell and Nelson, 1984), decision D6 of `docs/session-lifecycle-intent.md`.

| Part (constant) | What it keeps | Without it TLC is to find | Promise |
|---|---|---|---|
| `Remember` | a later generation is written over the one held | a later generation taken twice (`AtMostOnce`) | broken |
| `Latest` | a reset is a duplicate when the generation held is as late, not only equal | an older reset ending a session after a later one (`AtMostOnce`) | broken |
| `NeverEvict` | a full table refuses a new peer and evicts none it holds | an evicted peer's retransmission taken again (`AtMostOnce`) | broken |
| `RefuseFull` | a full table takes no new peer | a table past its room (`Bounded`) | kept |

Not modelled: progress, since a reset is asked by a peer and answered in the same step; the
lifecycle permit, which `lifecycle_verdict` judges before the table is asked.

### The second link and the faces to one node (2026-11-28)

Written for the rule S1 55 holds and the tables S4 26 holds, ahead of their move into SCE
documents, which waits until the move keeps their size.

| Module | Part (constant) | What it keeps | Without it TLC is to find | Promise |
|---|---|---|---|---|
| `SecondLinks` | `ZidRule` | two crossing links are judged by the zids | both links refused (`OneWhenSettled`) | broken |
| `SecondLinks` | `EstablishedHolds` | an established row keeps its place | both links carrying (`AtMostOne`) | broken |
| `FaceCollisions` | `Park` | a kept link waits for the face it replaces to leave | two faces to the node (`OneFace`), and the replaced face's departure taking the node's link out of the graph while the kept face stands (`GraphKept`), one configuration each | broken |
| `FaceCollisions` | `ThirdRefused` | a link to a node whose face is closing is refused | a kept link parked behind no face (`NoneLost`) | kept |

Not modelled there: links that went the same way and a superseded row's own refusal at the
confirmation, which with two crossing links decides no order (the loser is refused at its
acceptor first); the release of a closed link's rows; a face that cannot be closed alone; the
progress of a parked link, which waits on the departure of a face asked to close.

### The end-to-end counter: the sender's rollover and the receiver's verdict (2026-11-28)

Written with the move of the two senders' rollover rules into one SCE algorithm (W12, S11 3 and
S10 8): `counter_after`, asked by the end-to-end stream sender with `Wrap` restarting at 0 and by
the segment sender with `Restart` at its first number. Neither upstream preset has an end-to-end
counter; the frame is the application's payload.

| Part (constant) | What it keeps | Without it TLC is to find | Promise |
|---|---|---|---|
| `RefusalKeeps` | a refused message does not ask `counter_after`, so consumes no value | the next frame judged one message further on than it is, a loss that never happened (`Exact`) | broken |
| `WrapToZero` | past the largest value the stream sender restarts at 0, the bottom of the ring the receiver takes its step in | the frame after the wrap judged two messages on (`Exact`): a restart at the first number, the segment sender's rule, is right only for a reader that tells transfers apart by the number changing | broken |
| `RepeatAtZero` | a step of 0 is a repetition (`e2e_counter_verdict`'s first guard) | the baseline's frame again judged in range (`Exact`) | broken |
| `GapBound` | a step is in range only up to `max_gap` (its second guard) | a frame past the gap judged in range (`Exact`) | broken |

Not modelled: a stream that loses a whole ring of frames in a row, which no counter of that width
can tell from one that lost none (the promise's `Horizon`); a reordered stream; `set`, which puts
the value a caller names on the next frame; the profile's rule that keeps the baseline on a step
out of range, the joined report of a repetition and a step out of range, the CRC and the timeout.
The test `across_the_wrap_the_receiver_reads_every_loss_and_repetition_the_sender_made` of
`crates/wz-app-frame/src/e2e_rules_tests.rs` runs the same sequence on the code.

### A writer's fragment pacing (2026-11-28)

The mechanism is S1 29 of `docs/zenoh-logic-as-sce-kinds.md`: the `datagram-fragment-pacing`
policy's pacer, whose rule moved into the SCE algorithm `fragment_pacing_wait` the same day.
Neither upstream preset paces fragments; the promise is what a sender over a paced link relies on.

| Part (constant) | What it keeps | Without it TLC is to find | Promise |
|---|---|---|---|
| `Hold` | a fragment past the burst waits for the gap | three fragments written at one time (`Spaced`) | broken |
| `EndRun` | a datagram that is not a fragment ends the run | a fragment held just after one that is not a fragment (`LetsBurst`) | broken |
| `Restart` | the run starts again at one after a held fragment | two held fragments in a row (`LetsBurst`) | broken |
| `Subtract` | a held fragment waits the gap less the time already passed | a fragment written later than the gap after the last write (`BoundedDelay`) | broken |

Run by hand with TLC 1.7.4 on 2026-11-28, outside the judge: the holding configuration found no
violation in 57162 distinct states and refines the promise, and each configuration with a part
taken out found the violation the table names. Not modelled: a timer that wakes late, a clock
that goes back, and the time a write takes (the module's "Taken as given").

### The API of the zenoh-pico preset (2026-11-28)

`PicoApiService` is the top of the owner's goal of 2026-11-28, that the whole library refines a TLA+
statement of its API: what a program written to zenoh-pico 1.10.2's API may rely on, with no
mechanism in it, each clause read against the upstream source it cites in its head. The network
is environment, with the faults of a channel of SCE ADR 0115 D7 (amended 2026-11-23), and the
module says what a user sees of each: a duplicated frame nothing, a reordered frame a loss, a
lost frame a loss, a link lost whole a `Break`.

What it promises by a sample's class, while the link to the subscriber's session holds:

| Class | May be lost | Order | Repetition |
|---|---|---|---|
| best effort | any sample | the order put, per publisher and channel | none |
| reliable, congestion control DROP (a put's default) | any sample | the same | none |
| reliable, congestion control BLOCK | none (`ReliableNoGap`), given a stream link | the same | none |

A loss of the link may lose every sample in flight, of every class.

Its manifest entry is not `abstract`: the judge refuses an abstract module that nothing refines,
and the model that is to refine this one is the system model SCE's D7 generates and D12 composes,
which is not built. Until then the module is run by itself, to show what each of its checks stands
on. Its "parts" are its assumptions and the one clause of the API that a check stands on, each a
constant a configuration takes out; none of them is a mechanism. When the system model exists, the
entry becomes `abstract` and these runs move to the model that refines it.

| Assumption or clause (constant) | What it keeps | Without it TLC is to find |
|---|---|---|
| `WaitsForCallbacks` | close and an undeclaration return after the last run of the callbacks they end (the clause of close and undeclare) | a sample given to a subscriber after its undeclaration returned (`NothingAfterGone`) |
| `OneRoute` | the samples of a publisher reach a subscribing session over one chain of links; zenoh-pico judges order and repetition per peer | a later sample given before an earlier one (`InOrder`), and a sample given twice (`AtMostOnce`), one configuration each |
| `StreamLink` | the link under a reliable channel loses only whole (TCP, TLS); zenoh-pico takes a reliable frame by its order alone and asks for none again | a reliable BLOCK sample lost while the link held (`ReliableNoGap`) |
| `TimelyLink` | a link that holds delivers within the lease | a DELETE told of a token alive while its link held (`NoFalseDeath`) |
| the fairness of `LiveSpec` | a get's timeout comes | a get left waiting for ever (`GetsEnd`): no Final need come, and a query refused at its queryable is sent none |

Run by hand with TLC 1.7.4 on 2026-11-28, outside the judge (exit 0 holds, 12 an invariant
violated, 13 a temporal property violated):

| Configuration | Exit | Distinct states | Found |
|---|---|---|---|
| `PicoApiService.cfg` | 0 | 974934 | no violation |
| `PicoApiService_samples.cfg` | 0 | 492734 | no violation |
| `PicoApiService_liveliness.cfg` | 0 | 10284 | no violation |
| `PicoApiService_queries_live.cfg` | 0 | 21484 | no violation, `GetsEnd` holds |
| `PicoApiService_samples_without_waits.cfg` | 12 | 3234 | `NothingAfterGone` |
| `PicoApiService_samples_without_one_route_order.cfg` | 12 | 12492 | `InOrder` |
| `PicoApiService_samples_without_one_route_once.cfg` | 12 | 3030 | `AtMostOnce` |
| `PicoApiService_samples_without_stream_link.cfg` | 12 | 2678 | `ReliableNoGap` |
| `PicoApiService_liveliness_without_timely_link.cfg` | 12 | 199 | `NoFalseDeath` |
| `PicoApiService_queries_live_without_fairness.cfg` | 13 | 21484 | `GetsEnd` |

The states of a violating run are those TLC had found when it stopped, and depend on its workers.

What the mechanism promises above refine of it. Each is a hand model today; the system model that
would compose them under this promise is SCE ADR 0115 D7's, generated from the documents, and not
built.

| Mechanism promise | The part of the API promise it refines | Protocol model that refines it |
|---|---|---|
| `QueryFinalService` | QUERIES at the queryables' session, whole: `PicoApiService` instantiates it (`QF == INSTANCE QueryFinalService`) and takes each of its steps under the session's guards, so every behaviour of the API promise is one of it on that clause | `QueryFinals` (`Refines`) |
| `ResetOnceService` | `Break`: a peer's reset ends its session at most once per generation, so a retransmitted or older reset is a duplicated frame, which a user sees as nothing, and not a second loss of the link | `ResetGenerations` |
| `SecondLinkService` | `OneRoute` between two nodes that dial each other at once: one link carries, so samples and declarations between them travel one chain and none is seen twice | `SecondLinks` |
| `FaceCollisionService` | `OneRoute` at a router: at most one face to a node, and the routing graph holds a link to it exactly while one is held | `FaceCollisions` |
| `FragmentPacingService` | `TimelyLink`, in part: `BoundedDelay` bounds the delay a paced writer adds to a datagram by the gap, a part of what a link must keep within the lease | `FragmentPacing` |
| `EntityLifecycleService` | SESSION and GONE, at the grain of a call's begin and return: what runs while an undeclaration or a close waits, an end asked inside a callback, the closure's drop, the answers of refused calls; checked by hand, not by a mapping | `EntityLifecycles` |
| `E2eCounterService` | none: end-to-end protection is past the pico preset; it makes the losses SAMPLES allows countable to the application that reads the payload | `E2eCounters` |

Not modelled: a liveliness subscriber's history and the liveliness get; consolidation, except
that with `LATEST` the replies are given at the Final and none at a timeout, which the promise
allows; the key expression algebra past equality and one subscriber every key intersects; a
query's target and the keys of queryables; payloads, encodings, attachments, timestamps; matching
listeners and the advanced publisher and subscriber; the close of a publisher's or a token's own
session, which is their undeclaration here; a publisher and a subscriber of the same session,
whose delivery is within the session and is one the promise allows.

### The connection events of the pico C ABI (2026-11-28)

`conn-events/` holds the model of the owner's ruling on CN4 (`docs/c-abi-migration/feat-conn-scout.md`,
section 8) after DEC2 and the request R1 to R8 of `docs/c-abi-migration/conn-events-model.md`,
written and run by hand by the formal track. TLC's 26 runs answer as declared: four hold; twenty
break the property each names, one or two for each of the thirteen parts and two of progress, with
no fairness and with the dial role's alone; and two witnesses, declared as failing runs because
the judge has no form for a state that must be reached, show that the base size reaches a pool
place used again and a refusal with one place held and one with a face. The model also states an
inductive invariant, `IndInv`, which implies `SlotBound`, `InFlightBound`, `InOrder`,
`AtMostOnce`, `NothingAfterGone`, `RefusedOnlyWhenHeld`, `NoLostWakeUp` and
`AnnouncedByNumber`. Apalache 0.63.0, run by hand, holds base, step and implies at the base and
the four-change sizes, so those eight hold there for every length of execution, and the base at
the wider size, whose step and implies are in progress; taking out any one of the eleven parts
`IndInv` rests on breaks the step with the base holding. The manifest declares those runs
(`inductive`), which the judge hands to Apalache; the README there has each run's answer. It is a
directory of its own because the judge reads the modules beside the manifest it is given (SCE ADR
0146: the paths of a models manifest are read relative to its directory) and refuses a module there
that its manifest does not declare, so the gate runs the judge once on each manifest under
`docs/formal`.

### A session's declarations at its peers (2026-12-02)

Written before the code of lane D4 (`docs/design/d4-declarations-once.md`, section 8.1), as its
acceptance asks. Run by hand with TLC 1.7.4: the base holds (1,482 distinct states) and each
configuration below breaks what it names. The run without `Exclusion` is the zenoh-pico preset's
form (the ruling of 2026-12-02 on R1 of that design: off in the preset, on in wz's release
profiles); it still refines the service, whose promise without the switch does not hold `Exact`.

| Part (constant) | What it keeps | Without it TLC is to find | Promise |
|---|---|---|---|
| `Exclusion` | a destination that refuses a delta is excluded and told the state again when it returns | a synced peer that lacks a row (`Exact`) | kept (the preset's own) |
| `Synced` | a delta waits for the destination's transfer | a row told twice, by the delta and by the transfer (`AtMostOnce`) | broken |
| `KeysFirst` | the transfer sends key expressions before the entities that name them | an entity told before its key expression (`InOrder`) | kept: the promise states what a peer holds once its link is read, which the order of one transfer does not change; the order is the wire's clause |

Not modelled: the paced transfer (its cursor keeps the order and the once of the one-lap form,
and is compiled only where the pacing policy is reachable), the Interests a peer asks (a filtered
transfer), the caller's refusal where a declaration fails whole (local admission, a client's one
destination), and the queue a send waits in. A destination's refusal undoes nothing elsewhere, in
the model as in the engine.

### The life of what a program declares (2026-12-04)

The first promise of the SCE and thin-seam conversion of the zenoh-pico preset, written for the
place most fixes of the cooperative engine landed (a drop, a lock, a query's end, a close, a
callback) and where a program of the DLL sees a use after free, a deadlock or a callback after its
undeclaration. `EntityLifecycleService` is at the grain of the C API and names no mechanism;
`EntityLifecycles` is the structure the architecture aims at, not the code of today: one door of
the sans-I/O core through which every input passes and which takes each end once, the core's
outputs handed out only for a live row, the row's latch of calls in flight, the closure dropped at
the latch's last release, and an undeclaration and a close as asks the façade answers later
(`docs/c-abi-architecture.md`, P11 and section 8.5; `docs/c-abi-migration/sce-seam.md`, section
4.6). It refines the SESSION and GONE clauses of `PicoApiService`, whose undeclaration is one step,
by hand and not by a check: no mapping of the API promise's samples and queries onto this module
is written.

The promise chooses where zenoh-pico 1.10.2 is not what a program should rely on: an undeclaration
or a close made inside a callback returns (zenoh-pico's waits for that callback, which waits for it,
and never returns with threads), and an undeclaration of what a close ended waits as one made
before the close does (zenoh-pico's answers `_Z_ERR_SESSION_CLOSED` at once, with callbacks still
running). Its form `InsideWaits` says whether a call made inside a callback waits for the calls of
other threads: `FALSE` (no wait, the closure's drop is the program's signal) needs nothing of the
program; `TRUE` (the rule of section 8.5) needs the program never to make two threads wait for each
other, and without that order a close in one callback and an undeclaration in another wait for
ever.

Decided on 2026-12-04, under the owner's delegation:

1. The promise is the form `InsideWaits = FALSE`. A wait for callbacks is not made from inside a
   callback, for the reason a thread does not join itself (POSIX `pthread_join` of the calling
   thread answers `EDEADLK`) and a grace period is not waited from inside a read-side section
   (Linux RCU: `synchronize_rcu` there deadlocks, `call_rcu` defers the free). The free is deferred
   to the last release of the row's latch, which asks no order of the program. The form `TRUE`
   stays as the configuration that shows why it is not the promise. Section 8.5 of
   `docs/c-abi-architecture.md` states that form for an undeclaration and is to be amended by the
   lane that owns that file.
2. An undeclaration of what a close ended waits as one made before the close does, then answers
   CLOSED. Its return is the point after which no call of the row runs (linearizability, Herlihy
   and Wing, 1990), whichever call ended the row; zenoh-pico's answer at once leaves a program no
   point at which it may free the callback's context.
3. A declaration on a session whose close has begun answers `_Z_ERR_SESSION_CLOSED`, which names
   the cause. zenoh-pico 1.10.2 answers `_Z_ERR_SYSTEM_OUT_OF_MEMORY` there; the preset states
   this difference rather than copying it.

| Part (constant) | What it keeps | Without it TLC is to find | Promise |
|---|---|---|---|
| `StopAtEnd` | the core hands out no call of a row whose end it took | a call begun after the undeclaration returned (`NothingAfterEnd`) | broken |
| `LatchWait` | an end returns once its rows' latches count no call and their closures are dropped | an undeclaration returned before its closure was dropped (`NothingAfterEnd`) | broken |
| `InsideSkips` | on a thread inside a callback the wait leaves out that thread's own calls | a close made inside a subscriber's own callback never returning (`Ends`), as zenoh-pico's sync group waits | broken |
| `LastRelease` | a closure is dropped once no call of its row runs | a closure dropped while the callback that undeclared its row runs (`DropAfterCalls`) | broken |
| `EndOnce` | the door takes the end of a row once | a closure dropped twice: the close sweeping a row an undeclaration took, a timeout after a Final (`DropOnce`) | broken |
| `RefuseClosed` | the door refuses a declaration once a close has begun | a live row in a closed session (`ClosedHoldsNothing`) | broken |

`Ends` (every undeclaration and close returns, every drop owed is made, every get ends) holds under
`LiveSpec`, fails without its fairness, and fails in the form `InsideWaits` without `ProgramOrder`.
A row's callback is called at most `MaxCalls` times: a callback re-entered for ever on its own
thread never returns, which no fairness of one return excludes.

Run by hand with TLC 1.7.4 on 2026-12-04, outside the judge (`-lncheck final`, 12 workers):

| Configuration | Exit | Distinct states | Found |
|---|---|---|---|
| `EntityLifecycles.cfg` | 0 | 87985 | no violation, `Refines` and `Ends` hold (3 min 10 s) |
| `EntityLifecycles_handles.cfg` | 0 | 17168 | no violation |
| `EntityLifecycles_inside_waits.cfg` | 0 | 22180 | no violation |
| `EntityLifecycles_without_fairness.cfg` | 13 | 3419 | `Ends` |
| `EntityLifecycles_inside_waits_without_program_order.cfg` | 13 | 22360 | `Ends` |
| `EntityLifecycles_without_stop_at_end.cfg` | 12 | 102 | `NothingAfterEnd` |
| `EntityLifecycles_without_latch_wait.cfg` | 12 | 142 | `NothingAfterEnd` |
| `EntityLifecycles_without_inside_skips.cfg` | 13 | 62 | `Ends` |
| `EntityLifecycles_without_last_release.cfg` | 12 | 69 | `DropAfterCalls` |
| `EntityLifecycles_without_end_once.cfg` | 12 | 724 | `DropOnce` |
| `EntityLifecycles_without_refuse_closed.cfg` | 12 | 116 | `ClosedHoldsNothing` |

Each of the six configurations with a part taken out, run again with `Refines` alone as the judge
does, answers 13: the promise is broken without each part.

Candidate defects: where today's code is believed to differ from the promise, read on `origin/main`
at `2ce0c67a4d`. None is verified by a test or a run; each is a lead for the code's owners.

- `crates/wz-capi-pico/src/abi.rs:566` (`obj_drop`), the body of `z_undeclare_subscriber`
  (`crates/wz-capi-pico/src/pubsub.rs:4496`) and of every undeclaration `retire_doors!` makes:
  answers `Z_OK` for a gravestone and after the session's close, where the promise and zenoh-pico
  answer UNKNOWN (`_Z_ERR_ENTITY_UNKNOWN`) and CLOSED (`_Z_ERR_SESSION_CLOSED`).
- `crates/wz-capi-coop/src/engine.rs:14331` (`undeclare_row`, `None => {}`): an undeclaration whose
  row a close already took out of its table returns at once, with no wait for a call of the row
  running on another thread and before its closure is dropped; the promise waits there as before
  the close (`NothingAfterEnd`). zenoh-pico also returns at once there.
- `crates/wz-capi-coop/src/engine.rs:14385` (`wait_for_let_go`: `delivers_here`) and
  `crates/wz-capi-pico/src/ffi.rs:449` (`wait_at_most`: `InCallback::here`): the code keeps the form
  `InsideWaits = FALSE` (no wait on any thread inside a callback), where
  `docs/c-abi-architecture.md` section 8.5 states the form `TRUE`, which the model shows can wait
  for ever without an order of the program. One of the two is to change.
- `crates/wz-capi-pico/src/ffi.rs:449` with `crates/wz-capi-pico/src/session.rs:5291`: the door's
  wait for a session's closures is skipped on a thread inside a callback of any session, not only
  of the one closed, so a close of one session made in a callback of another may return before the
  closures of the first are dropped (two sessions, outside the model).
- Both leads on `crates/wz-capi-pico/src/ffi.rs:449` go with the door's wait, which D3-10 removes
  (`docs/design/d3-one-call-path.md` section 11.7): the join is the engine's alone, and its form
  inside a callback is `delivers_here`'s.

Of these four (D-a to D-d, in this order), three are paid in code by the landing filed as ledger
Round 4924 (merge `20bc4b4e2d`, ledger commit `50cc2d814f`), and the fourth by a later one:

- D-a: the C door answers an undeclaration with what it found, UNKNOWN for a gravestone and
  CLOSED for what a close ended (`1904ee5517`, `ce479d0c08`; an entity declared on a closed
  session, `57b9fe4be0`; the advanced subscriber, `7f41afdeac` and `f1ce650a10`).
- D-b: `undeclare_row` waits for the call and the drop of a row the close took, then answers
  CLOSED (`2394a6e5fd`); a declaration on a closing session is refused (`53af604a28`, decision 3).
- D-c: section 8.5 of `docs/c-abi-architecture.md` now states the form `InsideWaits = FALSE` that
  the code keeps (`43970545ba`, decision 1), with a test that ends another row from inside a
  callback (`7f02beaf1c`).
- D-d is paid by `a6179606e3`, which removes the door's `wait_at_most` from
  `crates/wz-capi-pico/src/ffi.rs`: the engine's undeclare and close join wait, and skip only
  inside a callback of the same session (`EngineDeliveries::delivers_here`,
  `crates/wz-capi-port/src/deliveries.rs`), held by the coop test
  `an_undeclare_inside_another_sessions_callback_waits_for_the_call`. The two other waits that
  asked a thread-wide mark (a miss listener's retraction, a column's join) ask their own engine
  since `ad239935cb` and `eff9aaee44`.

Not modelled: a query a queryable keeps, a background declaration, matching and connectivity
listeners and the advanced entities (whose rows keep the same promise), a get's cancellation, two
sessions, the samples and replies themselves.

### The transport chart and its seams (2026-12-04)

`transport/` holds the first model SCE generates of a wz document, the proposed transport chart
(`sources/session/proposed/transport.scxml`, `docs/c-abi-migration/transport-l2.md` section 6.8),
and the contract modules of the two seams beside it: `transport_seam`, the frames and the life of
the link, with SCE's standard `link_tx` imported below it (SCE ADR 0170, the amendment for the
first seam written above another), and `session_seam`, what the session keeps of the row. Every
`<sce:action>` of the chart is named as an operation of one of them; the close reason is the
chart's own data. Its README states the bounds of each run and why they suffice.

No seams manifest (`seams.json`) is written: it names a body of each seam and the statecharts the
repository runs, and no Rust body is written against either contract yet (`transport_tx.rs` in
wz-session-core implements no generated interface), while the chart is proposed and runs nowhere.

Carried:

- Import both seams and call them (sends as `sce:seam` invokes) when SCE order step 8 lets
  `model` translate a seam invoke (ADR 0170, the amendment of order step 6, item 12). The
  transport seam's header states, for each send, which state handles `dropped` and how.
- Send every timer to `#_internal` when `model` translates a delayed send to the internal
  queue: at SCE b0b41618233 it refuses one (`sce-build/src/formal/document_model.rs`, "a delay to
  the internal queue"), though `generate` advises it and SCXML 6.2.4 delivers it when due.
- The timed run of the chart, its deadlines judged on digital clocks, follows the landing of SCE's
  per-document timed module; the runs declared now are untimed.
- Run the manifest with `--record` once SCE's `Values.tla` parses again (SCE landing queue item
  697): no run of it has been made.
- SCE's `link_tx` writes its frame as `bytes[64]`, so the limit `frame_max` moves the transport
  seam's frame and not the frame below it; and its world counts no frames, so that a send hands the
  link one frame is not stated. Both are with the SCE session.

## 3. The judge is SCE's

- The judge wz runs is `sce-codegen formal models --manifest <file>` (SCE ADR 0146, D1 and D7),
  of the revision `vendor/sce` pins (ac5e3072e04, 2026-12-07), reached as every consumer reaches
  the pinned binary (`sce_codegen_ensure` and `sce_codegen_binary` of
  `scripts/lib/sce-codegen-oracle.sh`). It reads the modules beside the manifest, pins TLC 1.7.4
  and Apalache by digest in `sce-build/src/formal/toolchain.json`, fetches nothing
  (`sce-codegen formal install` does), refuses a manifest that names a tool, and leaves with 15 when
  a tool is missing.
- wz keeps no judge of its own: a second reader of TLC's answers would judge what the judge judges,
  and less soundly (TLC ends every violated property with exit 13 and names none of the temporal
  ones, so a property is read only by a run that checks it alone).
- A module SCE generates (`transport/`) carries the digest of the semantics it was generated
  against, and the judge refuses one generated at another revision: it is generated again at the
  revision wz pins, in the commit that moves the pin.

## 4. Order of work

1. Done: the promise and the protocol of the query's Final (sections 1 and 2).
2. Done: `vendor/sce` pins the judge, and Layer FM runs it (section 6).
3. Promises of the next mechanisms, level 1 first: each link's replay of the session's
   declarations in the cooperative engine, which tells whether every link's peer has been told them all
   (`crates/wz-capi-coop/src/engine.rs` @ `pub fn declarations_synced(&self) -> bool {`), and the
   unicast link (`sources/session/unicast_link.scxml`). The replay does the work of the
   declaration sync (S2 44 of `docs/zenoh-logic-as-sce-kinds.md`), a table of the tokio engine's
   alone that retires with `wz-runtime-tokio` at row T9 of `docs/design/tokio-engine-exit.md`
   (section 7.4 of the census, W16).
   The link is an SCE document already, so its protocol model is the one D7 generates; only its
   promise is written by hand.
4. When SCE builds D7 (`sce-codegen model`): the table of held Finals moves into an SCE document,
   and the model generated from it must refine `QueryFinalService`, as `QueryFinals` does now.
5. When SCE builds D4 and D8 (`sce-codegen formal traces`): runs recorded from the Rust engine
   (`crates/wz-capi-coop`) and from the C11 lane are read against the generated model.

## 5. What the models stand on

- TLC at the commit SCE's judge pins, built from its source, and the Java that runs it.
- The bounds of a configuration: two queries, two queryables, one row, one reply. An error past
  them is not found.
- The lines under "Taken as given" in `QueryFinals.tla`: which lock each step holds, read from the
  code at this revision. A change of the code that moves a lock moves the model's ground, and no
  check says so until level 5 reads runs of the code.
- That the promise is what a querier and a queryable rely on. A person reads it.

## 6. Layer FM: every manifest, judged

`layer_fm_formal_models` in `scripts/run-ci.sh` runs the pinned judge on `docs/formal/models.json`
and on every `docs/formal/*/models.json`. Exit 0 passes, 1 is a verdict, and 15 (a pinned tool
missing) is a FAIL. The lane has the judge install TLC and Apalache first, each with the Java it
runs on, under `~/.local`, fetching only what is not already the pinned one;
`scripts/lib/formal_tools.py` finds TLC and Java there for the one other reader of a module here,
`api_trace_check.py`. Each call of the judge takes one run and its time is printed;
`WZ_FM_SHARDS=N` with `WZ_FM_SHARD=K` takes one of every N runs of each manifest.

Each unit is judged at a memory of its own, `--memory`, from which the judge sizes the heap of its
tools, so the heap is the unit's and not the machine's. The memory is the least whole GB above the
most the unit was measured to hold at which the judge also ended as declared, read from
`unit-memory.json`. A unit that file does not hold, or holds under another key because a file it
reads has changed, is given 8 GB. The product of the action `formal-units` says each unit's `mem_gb`, and under
`memory` whether it is `measured`, `stale` or `unmeasured`, with the `samples`, `max_kb` and
`commit` of the measurement where there is one.
`bx --command formal-unit-memory` measures the units that have no measurement; its artifact,
`target/formal-unit-memory/unit-memory.json`, is committed here as `unit-memory.json`.

The hosted job `formal-models` of `.github/workflows/nightly.yml` builds the pinned `sce-codegen`
(`scripts/build-sce.sh`) and runs the layer in three shards, armed and installing. On a machine of
its own: `bash scripts/run-ci.sh --layer FM`.

A holding run records the distinct states it explores, and the judge refuses one that records
none or whose count moved: `sce-codegen formal models --manifest <file> --record` writes them, and
its diff is read before it is committed (only `states` may move).

## 7. What the judge at the pin refused of these manifests, and how each is met

Its declaration checks, run on 2026-12-08 with the pinned binary (`--only` naming no module, so
TLC ran nothing), refused nothing of `conn-events/models.json` or `transport/models.json`. What it
refused of the other two, each met by adding a run, never by taking a check out:

| Manifest | Refused | Met by |
|---|---|---|
| `models.json` | a holding run records no distinct states (QueryFinals, ResetGenerations, SecondLinks, FaceCollisions, E2eCounters, WzApiService, WzApi) | `--record`, its diff read (section 6) |
| `models.json` | `EntityLifecycles_without_fairness.cfg` and `_inside_waits_without_program_order.cfg` do not say whether the promise is broken or kept | broken without the fairness (`EntityLifecycleService`'s `Spec` carries it: TLC finds `Refines` violated); kept without the program's order (the promise takes `ProgramOrder` as given: `Refines` holds) |
| `models.json` | `WzApiService` and `WzApi` check invariants no run shows can fail | each part of `PicoApiService` taken out of `WzApiService` by a run of its own; `TimelyLink` and `StreamLink` out of `WzApi`; the refinements broken by mutants (section 8) |
| `models.json` | `WzApiService` refines `PicoApiService` and `WzApi` refines `WzApiService`, neither abstract | the promise written as ADR 0115 D1 has it: `ApiService`, abstract, which `PicoApiService`, `WzApiService` and `WzApi` each refine, the last two by a composition (section 8) |
| `models.json`, `app-transport/models.json` | `DeclarationReplicas_without_order.cfg`, and the runs without `SeeWritables` or `KeepLentRow` and `AppTransport_counter_wraps.cfg`, say the promise broken where TLC finds it kept | each declared kept, with why: the replicas' promise states what a peer holds once its link is read, not the order it reads in; the transport's promise is of safety alone and names no row |
| `app-transport/models.json` | `AppTransport_without_release_accepted_with_listener.cfg` declares `AcceptedLetGo` violated and checks `Refines` too (TLC names no temporal property it finds violated) | two runs of the same part, each checking one property |
| `app-transport/models.json` | `Unblocks`, `DrainedTold`, `Forgotten`, `CloseOnce` and `TypeOK` of `AppTransport`, and the checks of `AppTransportEndCause`, shown by no run to fail | runs of parts and mutants (`app-transport/README.md`, "Each check has a run that fails it"), and three parts of the causes |

## 8. wz's promise past the preset's, and a run of the code read against it (2026-12-08)

Two defects of the pico C ABI broke what `PicoApiService` and `EntityLifecycleService` state: a
close returned while a queryable's or a liveliness subscriber's callback it ended still ran on
another thread (`vendor/zenoh-pico/tests/z_api_callback_drop_on_undeclare_test.c` @
`void test_queryable_callback_drop_on_undeclare(bool background) {`, the close of
the background form), and a declared publisher's samples did not reach a peer that did not answer
its Interest. No check tied the code to the models, so the models did not see either.

**The promise.** The second defect is not one of the preset's promise: zenoh-pico 1.10.2 drops
the sample there too, a publisher's write waiting on its write filter
(`vendor/zenoh-pico/src/api/api.c` @ `// Check if write filter is active before writing`), and
the upstream control run of the defect lost it. Under the coordinator's ruling of 2026-12-08,
`PicoApiService` stays the preset's promise and a run of zenoh-pico is read against it alone;
`WzApiService` extends it with DELIVERED, wz's stronger promise, and a run of wz is read against
`WzApi`, which holds it. The difference is the row "a reliable BLOCK sample to a subscriber
whose session does not answer the publisher's Interest" of section 7 of
`docs/upstream-parity.md`, the table of where a preset departs from its original by decision,
which names this section; the two say one fact.

DELIVERED is stated with a settle: an environment step that says a lease has passed with every
link holding. A subscriber is known once a settle has passed since its declaration, so its
declaration has reached every session; under `TimelyLink` no settle passes while a reliable BLOCK
sample put to a known subscriber is still in flight, and a link lost forgets what was owed. The
configuration without `TimelyLink` finds the settle that passes with a sample owed.

**The composition.** `WzApi` joins the life and the data where they meet: a declaration is taken
by both, an undeclaration and a close begin in the life and end the data's entity when they
return, a callback begins in the life as the data hands it a sample, a query, a reply or a
liveliness telling, and a get's Final or timeout is both. It is the mapping of the API promise's
samples and queries onto the life promise. Its runs check
`RefinesData` and `RefinesLife`, run by Layer FM (section 6).

**The promise they refine.** `ApiService` is the promise of SCE ADR 0115, D1: what a program
written to the zenoh API may rely on of one session, every preset keeping it, and no mechanism
(no route, queue, frame or lease; nothing taken as given). It is abstract: it is run by what
refines it. `PicoApiService` refines it under the mapping of its variables, the samples due to a
subscriber being the reliable BLOCK samples in flight to it (`Refines`), and each of its parts is
needed for that. `WzApiService` and `WzApi` refine the same promise, each by a composition, as
SCE composes its timed module's (`W3CTest388Timed`, `TimedRefines == Refines /\ UntimedFair`):
`WzRefines == Refines /\ []DeliveredBySettle`, the refinement it extends from `PicoApiService`
with its own clause beside it, and `ApiRefines == WzRefines /\ RefinesLife`, the life's promise
beside that. That a behaviour of `WzApiService` is one of `PicoApiService` (`RefinesPico`) and one
of `WzApi` one of `WzApiService` (`RefinesData`) is still checked, each as a property of the
holding runs.

**What each check is shown to fail by.** `WzApiService` takes out each part of
`PicoApiService` in a run of its own, and `WzApi` `TimelyLink` and `StreamLink`; with each part
out the promise is broken, `TimelyLink` by DELIVERED and the rest by `ApiService`. Two runs
keep it, each saying why: `PicoApiService` without the clock's fairness (`ApiService` is of
safety alone) and `CallSampleUnpaid` (the joint's debt is no part of the promise: a settle waits
until nothing is owed). A refinement holds of each
step of a composition by construction, so its run puts a mutant in place of one step (the
"Mutants" of each module, TLC's `<-`): `SettleLosing` for `Settle` breaks `RefinesPico` (a settle
that loses what is in flight on a link that holds), `CallSampleUnpaid` for `CallSample` breaks
`RefinesData` (a delivery that leaves what it gave owed), and `CallSampleAfterEnd` for
`CallSample` breaks `RefinesLife` (a callback begun on a row whose end began). `NothingAfterGone`
is kept twice in `WzApi`: by the data's `WaitsForCallbacks` and by the life, which begins no
callback of a row whose end began. With either alone taken out it holds (TLC to the end at
`WzApi_samples.cfg`'s bounds, exit 0: without `WaitsForCallbacks`, 10,008 distinct states;
`CallSampleAfterEnd` alone, 42,855); `WzApi_samples_without_waits_mutant_after_end.cfg` takes out
both and finds a sample given after its subscriber's undeclaration returned.

`WzApi_liveliness.cfg` runs one liveliness subscriber. With two, TLC passed 36 million distinct
states and 5.6 GB with the threads' nestings still unexplored, and was stopped: a run of two is
owed, debt `wzapi-liveliness-two-subscribers`. It is read again by Apalache's symbolic run of the
invariants, or by TLC with the two subscribers a symmetry set (sound for the invariants; the two
refinements are temporal, where TLC's symmetry is not), and paid when a run of two subscribers
ends in Layer FM's time.

**The run of the code** (level 5): `api-trace/README.md`. The trace of the first defect is the
control: `api-trace/traces/refuse_close_returns_inside_query.jsonl` is refused at the close's
return; the second's, `refuse_settle_with_sample_owed.jsonl`, at the settle.

The checker is wz's until SCE's judge takes a trace of a hand-written model: SCE's `sce-codegen
formal traces` reads the runs of a document against `AppendixD`, and the runs of a door's and a
link's tables against `HostHandle` and `LinkChannel`, and no other model. Asked of SCE on
2026-12-08 (through its requests session); the checker moves into the judge when a traces
manifest can name a module, its configuration and the mapping of a run's events to its actions,
and judges altered runs the same way. Until then the move is debt `api-trace-checker-in-sce` of
`docs/formal/api-trace/README.md`, section 6.
