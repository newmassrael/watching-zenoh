# TLA+ model of who reads the links while the threads that read them wait

Status: reference, 2026-12-31.

A protocol and its configurations, judged by `sce-codegen formal models` (SCE ADR 0146) at the SCE
revision watching-zenoh pins. It is the rule by which a thread that reads links, and waits for room
inside a callback, sleeps (`Session::read_on` and `read_links_on` in
`crates/wz-capi-coop/src/engine/direct.rs`, `sleep_for_room` in `engine/room_wait.rs`,
`OwnerPool::mark_here` and `ring_waiting` in `engine/owners.rs`): on every link it read to its end, and
the last such thread left on every link there is. This directory has its own manifest: the judge reads
the modules beside the manifest it is given, and only those.

## 1. Files

| File | What it is |
|------|------------|
| `WaitingReads.tla` | The protocol: the owners, threads that each read the links, whose program a record calls and whose call waits for that link's peer; links that hold input at any time; one more link given at any time. It states `Watched`: where every owner sleeps in a call, each link is one some sleep is named by. |
| `WaitingReads.cfg` | Holds: two owners, two links and one given later. |
| `WaitingReads_without_*.cfg` | One part taken out each; the table below. |
| `models.json` | The manifest, in the format of SCE's `schemas/sce-formal-models.v1.schema.json`. |

## 2. What each part keeps

Each part taken out leaves a link that nobody reads and no sleep is named by, for as long as the calls
wait (`Watched`).

| Part | What it keeps | How the link is left without it |
|------|---------------|---------------------------------|
| `MarksFirst` | an owner says that it waits before it asks whether every owner does | two owners each ask before either says so, and each leaves the links to the other |
| `LastReadsAll` | the one that finds every owner waiting reads every link | the links of no call are read by nobody |
| `NamesRead` | what a wait read to its end it sleeps on | the links are read once, and what comes after is not |
| `OwnAlways` | a wait reads the link its call came from, whatever the others do | the last owner leaves that link to its holder, who does not read it |
| `GiveRings` | a link given to the owners has those that wait look again | the sleep of the last owner is named by the links there were |

The first part is Dijkstra's store before load ("Solution of a problem in concurrent programming
control", CACM 8(9), 1965): each owner raises its mark before it reads the others', so of two that wait
one at least sees the other. The rest is the condition a sleep must be named by, all of it: a sleep that
leaves a part of its condition unnamed is right only while it looks again at the clock.

## 3. Not modelled

A read of a link another thread holds for a moment, and more waits at once than the stack takes in one
sleep: both look again within a millisecond (`NextRead::LOOK`). The store a wait keeps what it read in,
which is full where the program is not heard for long: a link read no further is no part of the sleep
(`LineInOrder` in `docs/formal/line-in-order/` says what goes past then). The room itself, whose
wait is the stack's or its peer's ack, and the bound of the wait.
