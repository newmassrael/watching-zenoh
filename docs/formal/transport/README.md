# Models of the transport chart and its seams

Status: reference, 2026-12-22.

The models of `sources/session/proposed/`: the transport chart (`transport.scxml`) as SCE writes
its model, and the contract modules of the two seams that hold every host effect it has
(`transport_seam.scxml`, the frames and the life of the link, stacked on SCE's standard
`link_tx`; `session_seam.scxml`, what the session keeps of the row). Every module here is written
by `sce-codegen`, never by hand, and is judged by `sce-codegen formal models --manifest
docs/formal/transport/models.json` (SCE ADR 0146) at the SCE revision watching-zenoh pins.

| File | What it is |
|---|---|
| `TransportChart.tla`, `TransportChartFlat.tla` | The chart's model over Appendix D and its flat module as the zenoh presets build it (`lease-expiry-close` off): `sce-codegen model --features ... --module TransportChart --queue-slots 1 --delayed-slots 2`, and the same with `--flat`. The features are the ones `scripts/formal/regen-transport-models.sh` names and what each requires in `sources/features/wz-session-core.scxml`. |
| `TransportChartLeaseClose.tla`, `TransportChartLeaseCloseFlat.tla` | The same as the zenoh-pico presets build it: the same features and `lease-expiry-close`, `--module TransportChartLeaseClose`, and the same with `--flat`. |
| `TransportChartAssumptions.tla`, `TransportChartLeaseCloseAssumptions.tla` | The constants each flat module is run with and what is assumed of them, which the flat module extends: the same command with `--assumptions`. |
| `TransportChart.cfg` | Holds: `ChildrenExitFirst`, `ParentsEnterFirst`, `NoOverflow` and `Refines`, every outside event arriving whenever the row is settled. |
| `TransportChartFlat.cfg` | The same constants and invariants for Apalache's run over the flat module (the symbolic run). |
| `TransportChart_without_exit_order.cfg`, `TransportChart_without_entry_order.cfg` | A part of Appendix D taken out: a compound left before its child (`ChildrenExitFirst`), a child entered before its compound (`ParentsEnterFirst`). |
| `TransportChart_below_queue_cutoff.cfg`, `TransportChart_below_delayed_cutoff.cfg` | One below each cutoff: no room for an event, and room for one delayed send where an opening handshake keeps two pending (`NoOverflow`). |
| `TransportChartLeaseClose*.cfg` | The same six configurations, of the module of the zenoh-pico presets. |
| `TransportSeam.tla`, `TransportSeam.cfg` | The contract module of `transport_seam` (`sce-codegen contract-module`), with the configuration `--config` writes and its integers raised to 0..7. |
| `SessionSeam.tla`, `SessionSeam.cfg` | The contract module of `session_seam` and the configuration `--config` writes. |
| `models.json` | The manifest (`"v": 1`). |
| `seams.json` | The seams manifest (`sce-formal-seams.v1`): the Rust body of each seam, the limit it is built with, and the changes of it the proof must refuse. |

Each is written from the work tree's root with the document's path relative to it, so no path of a
machine enters a module. The chart's modules of both variants are written together, and with those of
a group member's chart (`docs/formal/group-tokens`), by
`bx --action formal-transport-models` (`scripts/formal/regen-transport-models.sh`), with the
sce-codegen of the pinned SCE. The landing queue runs it on each candidate that moves the document, what
it imports or the pin, so a commit carries the source alone; what a move changes in `models.json` (the
events from outside, the counts of states) is written by hand. The units of a commit (the product
`formal-units`) are listed of the modules it holds, before the landing writes them again, so a commit that
gives `models.json` a module the tree does not have yet holds its first writing too. Layer B2 writes the modules again the
same way and fails when one is not what is committed.

## 1. The bounds, and why each is small enough

- **The chart.** `ArriveSettled = TRUE`: the host hands a row one event at a time and runs it to
  completion, which is what the drive loop does, so the number of events from outside needs no
  cut (`MaxOutside` is unread). The events from outside are the 33 the host sends, the four
  admission refusals of an accepted link among them; the ten timers are the machine's own and are
  not among them. The untimed model keeps no instant: the words the host writes (`heard_ms`,
  `sent_ms`) stay at their initial values, since no event writes them, and `close_reason` takes
  0, 2, 4 and 7, and 5 where `lease-expiry-close` is on, so the data is finite. The queues are held at one slot
  (`--queue-slots 1`; `QueueCapacity = 1`, a settled row has at most one event waiting) and the
  delayed sends at two, the capacity the chart declares (`sce:scheduler-capacity="2"`, which
  `--delayed-slots 2` holds; a waiting state and its composite arm two, and every exit cancels its
  own); the runs one below each show them as cutoffs. `CallsComplete = TRUE`, as `Refines` takes it: the
  chart makes no call that waits for its completion (`WaitingCalls == 0` in the flat module), so a host
  that completes none has the same behaviours and is no run of its own. There are two variants, one per setting of
  `lease-expiry-close`, a preset axis: zenoh-pico's lease task tells the peer with a Close
  carrying EXPIRED, zenoh's reader ends the link with none. Each is modelled and judged on its own.
- **The transport seam.** Byte strings over two byte values up to two bytes (data independence:
  a contract only copies and compares them), and integers 0 to 7, which hold every message id the
  codec writes (1, 2, 3, 4, 7) and every close reason, so each send reaches `sent`.
- **The session seam.** Four booleans; no constant bounds it.

## 2. The safety properties

`sources/session/proposed/transport_properties.scxml` states what the chart guarantees as its
user sees it under every preset, in SCE's properties form (SCE ADR 0115 D15): one observation per
macrostep, the event taken, the states the row is in and the close reason it publishes
(`close_reason` is `sce:direction="out"` for that). How the row leaves Established and the reason
its Close carries differ with `lease-expiry-close`, and a part that names the lease's Close would
hold for nothing in the search without it, so those two are stated once per setting:
`transport_lease_silent_properties.scxml` (the zenoh presets) and
`transport_lease_close_properties.scxml` (the zenoh-pico presets). Two explorations name the
searches: `transport_exploration.scxml` (the feature selection of `TransportChart`) and
`transport_lease_close_exploration.scxml` (the same and `lease-expiry-close`), each with the 33
events from outside and no count of them, since the properties assume settled arrival. Each
guarantee cites the upstream behaviour it mirrors in its comment, and names the alterations of the
closed list the coverage run applies that must break it:

| Guarantee | Document | What it states | The alteration that breaks it |
|---|---|---|---|
| `TR-OPEN-ORDER` | every preset | The dialling side enters SentInitSyn only from Dialing on `dial.made`, GotInitAck only from SentInitSyn on `init_ack.received`, and each of those steps does enter it | the transition `init_ack.received` of SentInitSyn taken out |
| `TR-ACCEPT-ORDER` | every preset | The taken side enters AwaitingInitSyn only from Idle on `link.taken`, SentInitAck only from AwaitingInitSyn on `init_syn.received`, and each step does enter it | the transition `init_syn.received` of AwaitingInitSyn taken out |
| `TR-ESTABLISHED-ENTRY` | every preset | Established is entered only by `open_ack.received` in GotInitAck or `open_syn.received` in SentInitAck, and each of them enters it | the transition `open_ack.received` of GotInitAck taken out |
| `TR-ESTABLISHED-EXIT` | lease close | Established is left only on a close sent or received, the lease, a link loss or a link unable to carry more; a local close and the lease go to Closing, a received close or a loss lets the link go | the transition `session.close` of Established taken out; the condition of the lease's re-arm made true |
| `TR-ESTABLISHED-EXIT` | lease silent | The same, but the lease lets the link go as a loss does, with no Close | the same two |
| `TR-CLOSE-REASON` | lease close | Every entry into Closing writes one reason: 5 for the lease, 2 for a framing error or a node at its count of sessions, 7 for a dial to this node, 4 for a peer at its count of links, 0 for every other | the value the lease's transition writes changed; the value `admission.to_self` writes changed |
| `TR-CLOSE-REASON` | lease silent | The same without the lease, which does not lead to Closing | the value `admission.to_self` writes changed |
| `TR-LEASE-TIMER` | every preset | `lease.check` is taken only in Established or MemberActive | the cancel of the lease in the onexit of Established taken out |
| `TR-KEEPALIVE-TIMER` | every preset | `keepalive.tick` is taken only in Established | the cancel of the keep-alive in the onexit of Established taken out |
| `TR-STEP-TIMERS` | every preset | Every other delayed send is taken only in the state that made it | the cancel of the dial deadline in the onexit of Dialing taken out |

Each is a safety property. The judged runs, from the work tree's root, are four, each
`sce-codegen formal properties --workers 1 --properties <document> --exploration <search>
--coverage --record` with its pair under `sources/session/proposed/`:
`transport_properties.scxml` within each of the two explorations,
`transport_lease_silent_properties.scxml` within `transport_exploration.scxml`, and
`transport_lease_close_properties.scxml` within `transport_lease_close_exploration.scxml`. Each is
TLC over the untimed module, the vacuity check on every part of each guarantee, and the coverage
run, which refuses a guarantee that no alteration breaks. TLAPS proves them for every size once
SCE takes the bounds as constants (SCE ADR 0179 step 5).

What is carried, and why:

- **Liveness over the timed module.** That the lease and the keep-alive stay armed for as long as
  the row is Established, and that every delayed send comes due, are decided by time. In the
  untimed module an environment that keeps giving events the state ignores keeps a due send from
  coming due, so these are stated once the timed module is judged.
- **The lease's re-arm.** The expiry a receipt moved re-arms in Established; the model reaches it
  only once `heard_ms` is a value the host writes (`sce:direction="in"`). Until then neither
  `TR-ESTABLISHED-EXIT` nor `TR-CLOSE-REASON` names it, since a part the search cannot reach
  would be vacuous.
- **Settled arrival.** Assumed, not discharged: it is how the drive loop runs a row, one event per
  call, and the chart's timers are judged under it.

## 3. The bodies of the two seams

`crates/wz-session-core/src/seams/` holds the body of each seam over the interface SCE generates
from its document: `TransportRowBody` (`transport_body.rs`, the link a row holds) and
`SessionRowBody` (`session_body.rs`, what the session keeps of the row). Each holds only the
seam's abstract state and reaches everything else through its world, so the locks, the lanes and
the runtime are the world's adapter, written when the runtime switches to the machine; nothing calls
a body yet. The generated units beside them are `sce-codegen generate -l rust --with-imports` of
each document (the transport's with `--limit frame_max=2048`, the limit `seams.json` declares),
formatted by rustfmt; the judge holds each to its document by its source-hash.

`sce-codegen formal seams --manifest docs/formal/transport/seams.json` reads each body against the
completeness condition (SCE ADR 0170 D5), proves its init and each operation against the seam's
contracts with Kani, and requires each declared change to be refused:

| Body | The change that must be refused | What it breaks |
|---|---|---|
| `TransportRowBody` | `send_init_ack_with_cookie` encodes INIT without the A flag | an InitAck read as an InitSyn |
| `TransportRowBody` | the link's answer replaced by `sent` | a dropped frame answered sent |
| `TransportRowBody` | `release_link` leaves `open` set | a released link still held |
| `TransportRowBody` | `send_close_frame_with_reason` encodes reason 0 | the Close carries another reason |
| `SessionRowBody` | `leave_established` leaves `up` set | the face stays up after Established |
| `SessionRowBody` | `emit_peer_lost` leaves `member` set | a lost member stays admitted |

The link seam below writes its frame as `bytes[64]`, a bound the limit `frame_max` does not move,
so the transport body hands the link only a frame of at most 64 bytes and answers `dropped` for a
longer one. The conversion it makes for that, `LinkTxBytes64::from_slice`, is a call the
completeness condition does not admit at SCE b0b41618233 (clause 4 admits the constructors of the
seam's own byte strings, not of a seam's below), so the judge refuses the transport body there
until SCE either names the link seam's bound, so that one limit moves both frames and the body
hands the link the encoded frame as it is, or admits the byte strings of a seam below.

## 4. Judged

The chart has two models, one per setting of `lease-expiry-close`; TLC holds each, and each
model's four violating runs break what they take out (exit order, entry order, a queue below its
cutoff, delayed sends below theirs). The distinct states of each holding run, the two seams'
among them, are `models.json`'s.

The two symbolic runs are not judged yet: Apalache 0.63.0 refuses both generated flat modules for a
recursive `LAMBDA`, so they record no depth. No operator of the modules calls itself. In their
`DocExecute` the effects of two blocks (`onentry Established` and `onentry MemberActive`) write a
`LAMBDA` inside the body of another, which no flat module SCE judges by Apalache does; that this
is what it refuses is read from the text and not shown by a run. The modules are SCE's output
(`sce-codegen model --flat`), so the change is SCE's to make, and both runs stay declared.

Not judged yet: the properties, whose generated module SANY refuses at SCE 47a3e50b32b (the
driver writes `{DOCUMENT_PREFIX}NoEvent` unsubstituted; fixed on SCE's side, waiting to land); and the bodies, whose
seams manifest `formal seams` read with no problem in its declaration (it lists the actions of the
chart no seam covers yet, since the chart imports neither seam) and stopped where it asks for Kani.

## 5. Upstream runs as traces

[upstream-traces.md](upstream-traces.md) is the catalogue of transport behaviours the pinned zenohd
is recorded doing, the lane that records them (`bx --command upstream-traces`), and how a capture
maps onto the chart's inputs and seam operations. SCE ADR 0190 states the judge of such a run seen
from outside; the port from a capture to its observed-run schema is not written, so no capture is
judged against the model yet.
