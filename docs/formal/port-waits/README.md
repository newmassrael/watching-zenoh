# TLA+ model of the waits of a session on Windows

Status: design, 2026-12-31. No build holds code of this protocol; the model comes before it.

A session on Windows waits on one completion port. Today a put that waits for room on its link takes
packets off that port as the reader does, one of them at a time, and hands the reader what is the
reader's. So what arrives while a put waits wakes the put, and only then the reader: two threads have
to be given a processor where one is enough. Here nobody but the reader takes packets, and room is
told by an event the puts share with the reader.

This directory has its own manifest, judged by `sce-codegen formal models` (SCE ADR 0146) as the
others of `docs/formal` are.

## 1. Files

| File | What it is |
|------|------------|
| `PortWaits.tla` | The protocol: the puts, the reader, the event, the port and the tie between them. Its head says what it keeps and what it takes as given. |
| `PortWaits.cfg`, `PortWaits_three.cfg` | Two puts and the reader, and three. The first checks progress too. |
| `PortWaits_without_*.cfg` | One part taken out each, or the fairness; the table below. |
| `models.json` | The manifest, in the format of SCE's `schemas/sce-formal-models.v1.schema.json`. |

## 2. What each part keeps

| Part | What it keeps | Without it there is |
|------|---------------|---------------------|
| `ReaderAlone` | nobody else takes what arrived | an input in the hands of a put that has yet to run (`NobodyBetween`) |
| `OneLeads` | one put clears the event and sleeps on it | a put that cleared the signal of another between that one's look and its sleep (`RoomSeen`) |
| `ClearFirst` | a leader clears the event, then looks | room made between the look and the clearing, told to nobody (`RoomSeen`) |
| `FollowerLooks` | a put behind a leader looked with the lock held | room made before the leader cleared the event (`RoomSeen`) |
| `HandOn` | a leader that leaves wakes those behind it | a put asleep with nobody leading (`RoomSeen`) |
| `TieFirst` | the reader ties the event to its port, then looks | room made between the two (`ReaderRoomSeen`) |
| `ReaderClears` | the reader clears an event its tie was spent on | a reader woken over and over by one signal (`Quiet`) |
| `RingFirst` | it makes the leader's own timer due with it | a leader that sleeps past the signal of its own link (`RoomSeen`) |

## 3. Why the event tells of readiness and not of a send's end

A send could be left standing with the event in its `OVERLAPPED` instead, as the sends of a build of
today stand on the port. With the low bit of that event set the send queues no packet, and is then an
operation of the thread that posted it: what is known of the system, not asked of a host yet, is that
it ends with that thread and that its end is written in that thread. A program may put from a thread
that ends right after, and the bytes must go all the same
(`crates/wz-runtime-posix/src/windows/stream.rs` @ `fn a_standing_send_outlives_the_thread_that_posted_it`).
Without the bit the end is written only as the packet is taken, which is the reader's to do. Both put
a thread between the room and the one that waits for it. `WSAEventSelect` with `FD_WRITE` names no
thread and no operation: the send is made in its call, and made again once there is room.

## 4. The counts of the states

The two counts in `models.json` are those of a walk of the same steps written by hand outside this
repository, before the judge ran. A count the judge reads otherwise is a difference between that walk
and the module, and is to be looked at before it is recorded.

## 5. Not modelled

Time: a put's end of time may come at any moment while it sleeps, and nothing says how late a thread
runs once it is called. The bell that has every put look again, which sets the event as room does.
Two threads that wait for input at once, as while a session opens: the second waits behind the first,
as today. A socket the system would not associate with the port or give the event, whose waits look.
Sockets moved between ports.
