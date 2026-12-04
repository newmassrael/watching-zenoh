# The transport chart and its two seams

The models of `sources/session/proposed/`: the transport chart (`transport.scxml`) as SCE writes
its model, and the contract modules of the two seams that hold every host effect it has
(`transport_seam.scxml`, the frames and the life of the link, stacked on SCE's standard
`link_tx`; `session_seam.scxml`, what the session keeps of the row). Every module here is written
by `sce-codegen`, never by hand, and is judged by `sce-codegen formal models --manifest
docs/formal/transport/models.json` (SCE ADR 0146) at the SCE revision watching-zenoh pins.

| File | What it is |
|---|---|
| `TransportChart.tla`, `TransportChartFlat.tla` | The chart's model over Appendix D and its flat module: `sce-codegen model --features face-departures session-multicast session-unicast-accept transport-keepalive rx-control rx-push rx-response --module TransportChart --queue-slots 1 --delayed-slots 2`, and the same with `--flat`. |
| `TransportChart.cfg` | Holds: `ChildrenExitFirst`, `ParentsEnterFirst`, `NoOverflow` and `Refines`, every outside event arriving whenever the row is settled. |
| `TransportChartFlat.cfg` | The same constants and invariants for Apalache's run over the flat module (the symbolic run). |
| `TransportChart_without_exit_order.cfg`, `TransportChart_without_entry_order.cfg` | A part of Appendix D taken out: a compound left before its child (`ChildrenExitFirst`), a child entered before its compound (`ParentsEnterFirst`). |
| `TransportChart_below_queue_cutoff.cfg`, `TransportChart_below_delayed_cutoff.cfg` | One below each cutoff: no room for an event, and room for one delayed send where an opening handshake keeps two pending (`NoOverflow`). |
| `TransportSeam.tla`, `TransportSeam.cfg` | The contract module of `transport_seam` (`sce-codegen contract-module`), with the configuration `--config` writes and its integers raised to 0..7. |
| `SessionSeam.tla`, `SessionSeam.cfg` | The contract module of `session_seam` and the configuration `--config` writes. |
| `models.json` | The manifest (`"v": 1`). |

Each is written from the work tree's root with the document's path relative to it, so no path of a
machine enters a module.

## The bounds, and why each is small enough

- **The chart.** `ArriveSettled = TRUE`: the host hands a row one event at a time and runs it to
  completion, which is what the drive loop does, so the number of events from outside needs no
  cut (`MaxOutside` is unread). The events from outside are the 29 the host sends; the ten timers
  are the machine's own and are not among them. The untimed model keeps no instant: the words the
  host writes (`heard_ms`, `sent_ms`) stay at their initial values, since no event writes them,
  and `close_reason` takes 0, 2 and 5, so the data is finite. The queues are held at one slot
  (`--queue-slots 1`; `QueueCapacity = 1`, a settled row has at most one event waiting) and the
  delayed sends at two (`--delayed-slots 2`; a waiting state and its composite arm two, and every
  exit cancels its own); the runs one below each show them as cutoffs. The variant is the one the
  feature selection above names.
- **The transport seam.** Byte strings over two byte values up to two bytes (data independence:
  a contract only copies and compares them), and integers 0 to 7, which hold every message id the
  codec writes (1, 2, 3, 4, 7) and every close reason, so each send reaches `sent`.
- **The session seam.** Four booleans; no constant bounds it.

## Not run yet

No run of this manifest has been made: SCE's `Values.tla` does not parse at b0b41618233, which
every generated model extends, and the fix is in SCE's landing queue (item 697). The first judged
run is `sce-codegen formal models --manifest docs/formal/transport/models.json --record`, which
writes each holding run's count of states and the depth the symbolic run needs; until then the
symbolic run is refused for want of that depth, as the judge refuses any such run.

## Upstream runs as traces

[upstream-traces.md](upstream-traces.md) is the catalogue of transport behaviours the pinned zenohd
is recorded doing, the lane that records them (`bx --command upstream-traces`), and how a capture
maps onto the chart's inputs and seam operations. The judge that reads those captures against the
model above waits on SCE's ADR for observed-only traces.
