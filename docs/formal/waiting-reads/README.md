# TLA+ model of who reads the links while the threads that read them wait

Status: reference, 2026-12-31.

A protocol and its configurations, judged by `sce-codegen formal models` (SCE ADR 0146) at the SCE
revision watching-zenoh pins. It is the rule by which a thread that reads links, and waits for room
inside a callback, sleeps (`Session::read_on` and `read_links_on` in
`crates/wz-capi-coop/src/engine/direct.rs`, `sleep_for_room` in `engine/room_wait.rs`,
`OwnerPool::mark_here` and `shed` in `engine/owners.rs`): on every link it keeps, an owner keeping no
link but that of its call while it waits, and the session's seat every link no owner has. This directory
has its own manifest: the judge reads the modules beside the manifest it is given, and only those.

## 1. Files

| File | What it is |
|------|------------|
| `WaitingReads.tla` | The protocol: the seat and the owners of one session, threads that each keep some of its links, whose program a record calls and whose call waits for that link's peer; links that hold input at any time, and are given to an owner and back. It states `Watched`: the sleep of a thread is named by every link the thread keeps. |
| `WaitingReads.cfg` | Holds: the seat, two owners and three links. |
| `WaitingReads_without_*.cfg` | One part taken out each; the table below. |
| `models.json` | The manifest, in the format of SCE's `schemas/sce-formal-models.v1.schema.json`. |

The count of states the manifest records was reached by a breadth-first search of the same transitions
written apart from TLC; the first run of the judge says whether TLC counts the same.

## 2. What each part keeps

Each part taken out leaves a link that nobody reads and no sleep is named by, for as long as the call
waits (`Watched`).

| Part | What it keeps | How the link is left without it |
|------|---------------|---------------------------------|
| `ShedsOthers` | an owner that waits gives the seat every link but that of its call | its other links stand behind the call |
| `ShedRings` | the seat, where it waits too, is told of the links given back to it | the seat's sleep is named by the links it kept before |
| `SeatReadsAll` | a waiting seat reads every link it keeps | the links of no call are read by nobody |
| `NamesRead` | what a wait read to its end it sleeps on | the links are read once, and what comes after is not |
| `OwnAlways` | a wait reads the link its call came from | no other thread reads that link, which its call holds |

The give and the ring are the order of an event count (Reed and Kanodia, "Synchronization with
eventcounts and sequencers", CACM 22(2), 1979): the seat notes the count before it asks which links it
keeps, the owner moves the count once the links are the seat's, and the seat sleeps only where the count
stood. The rest is the condition a sleep must be named by, all of it: a sleep that leaves a part of its
condition unnamed is right only while it looks again at the clock.

The model has one session. An owner serves one session at a time, so no link of another session stands
behind its call, and what a session's threads wait for is that session's alone; an owner that goes to
another session gives this one's links back first (`Leaves`).

## 3. Not modelled

A read of a link another thread holds for a moment, and more waits at once than the stack takes in one
sleep: both look again within a millisecond (`NextRead::LOOK`). The store a wait keeps what it read in,
which is full where the program is not heard for long: a link read no further is no part of the sleep
(`LineInOrder` in `docs/formal/line-in-order/` says what goes past then). The room itself, whose
wait is the stack's or its peer's ack, and the bound of the wait. A callback that waits for something else
and says nothing: another owner sees its turn stand by the session's clock and gives its links back for it
(`OwnerPool::shed_stuck`), which is the same give, later.
