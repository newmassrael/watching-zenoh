# TLA+ model of what a session hands its program behind a query that waits

Status: reference, 2026-12-31.

A protocol and its configurations, judged by `sce-codegen formal models` (SCE ADR 0146) at the SCE
revision watching-zenoh pins. It is the rule by which a session hands its program what a link brings
while it owes that link answers (`Session::line_next` and `DirectSink::hand_kept` in
`crates/wz-capi-coop/src/engine/direct.rs`, over the store of `engine/parked.rs`; section 5 of
`docs/design/reader-stops-for-room.md`): from the first query that waits on, everything is kept in the
order sent, and the oldest record that is no query goes past the queries only where the store has no
room for what comes next. This directory has its own manifest: the judge reads the modules beside the
manifest it is given, and only those.

## 1. Files

| File | What it is |
|------|------------|
| `LineInOrder.tla` | The protocol: two sessions, a bounded stream each way and a bounded store each. Each asked its queries and sent its puts before either read, and sends a put more at any time; a query handed makes answers, sent as the stream has room. It states `InOrder` and `PassedForRoom`, and the progress `Ends`. |
| `LineInOrder.cfg` | Holds: the two invariants. |
| `LineInOrder_live.cfg` | Holds: `Ends` under `LiveSpec`, the fairness of each session. |
| `LineInOrder_live_without_fairness.cfg` | Violates `Ends` under `Spec`: a session that stops for good. |
| `LineInOrder_*without_*.cfg` | One part taken out each; the table below. |
| `models.json` | The manifest, in the format of SCE's `schemas/sce-formal-models.v1.schema.json`. |

## 2. What each part keeps

| Part | What it keeps | Without it TLC is to find |
|------|---------------|---------------------------|
| `KeepsRecords` | what comes behind a query that waits is kept, whatever it is | a put handed before the query sent before it with room to keep it (`PassedForRoom`) |
| `Escapes` | with no room for what comes next, a record goes past the queries before it | two sessions that each owe an answer the other's stream has no room for, neither reading on (`Ends`) |
| `OldestFirst` | the record that goes past is the oldest of the line | a put handed before one sent before it (`InOrder`) |
| `LineFirst` | what the line holds goes before what the link's stream does | the same (`InOrder`) |

The two promises cannot both be kept whole with a bounded store. A query handed makes messages the
other way, so sessions that fill each other's stream wait on each other where the order is never left:
the message-dependent deadlock of request and reply over one channel (Song and Pinkston, "A
progressive approach to handling message-dependent deadlock in parallel computer systems", IEEE TPDS
14(3), 2003). The way past is an escape in the sense of Duato's condition ("A new theory of
deadlock-free adaptive routing in wormhole networks", IEEE TPDS 4(12), 1993): what takes it waits for
nothing of the peer's. `Ends` says it is enough, `PassedForRoom` that it is taken for want of room
alone, and `InOrder` that what takes it stays in order among its own kind, so an answer never
goes before a put its peer sent before it.

## 3. Not modelled

More than one link on one store: a query of one link the store has no room for has the records of every
link go past their queries (`Session::want_room`), each line as the one here does. The numbers a peer
declares keys under (`DirectSink::keep_in_line`): a declaration of a number that names a key already
waits until no record is kept. A record longer than the store, which is handed where nothing but
queries is kept before it. A message in fragments, whose room is taken before its last. Queries alone
that fill both the store and the stream each way, which nothing can go past.
