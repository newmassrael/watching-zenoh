# TLA+ model of the waits of a session on Windows

A session on Windows waits on one completion port, which nobody but its reader takes packets off.
What arrives while a put waits for room on its link therefore wakes the reader itself, and never by
the hand of the put, which would have to be given a processor first. Room is told by an event of the
port, which the puts sleep on and the reader ties to its port where it owes a link itself.

The code is `crates/wz-runtime-posix/src/windows/posted/rooms.rs` (the event, who waits on it and who
clears it) and `crates/wz-runtime-posix/src/windows/posted.rs` (the port and the move of a socket).

This directory has its own manifest, judged by `sce-codegen formal models` (SCE ADR 0146) as the
others of `docs/formal` are.

## 1. Files

| File | What it is |
|------|------------|
| `PortWaits.tla` | The protocol: the puts, the reader, the event of each port, the port and the tie between them. Its head says what it keeps and what it takes as given. |
| `PortWaits.cfg`, `PortWaits_three.cfg`, `PortWaits_moved.cfg` | Two puts and the reader, each with a link of its own; three puts; and two puts to one link, which is moved to another port. The first and the last check progress too. |
| `PortWaits_without_*.cfg` | One part taken out each, or the fairness; the table below. |
| `models.json` | The manifest, in the format of SCE's `schemas/sce-formal-models.v1.schema.json`. |

## 2. What each part keeps

| Part | What it keeps | Without it there is |
|------|---------------|---------------------|
| `ReaderAlone` | nobody else takes what arrived | an input in the hands of a put that has yet to run (`NobodyBetween`) |
| `ArmAnew` | the socket is given the event at each wait | a put that sleeps on a link another put filled with a send that did not fail, which the system owes no signal (`RoomSeen`) |
| `ClearFirst` | a put clears the event, then gives it to its socket | room told at once and cleared unseen (`RoomSeen`) |
| `ClearRings` | whoever clears the event makes the other puts named on it look again | a put that sleeps past the signal of its own link (`RoomSeen`) |
| `TieFirst` | the reader ties the event to its port, then gives it to its socket | room told between the two, and cleared by a put (`ReaderRoomSeen`) |
| `ReaderClears` | the reader clears an event its tie was spent on | a reader woken over and over by one signal (`Quiet`) |
| `MoveRings` | a link moved to another port makes the puts named on the first look again | a put asleep on an event its link signals no more, once another put armed it (`RoomSeen`) |
| `NameHeld` | a put reads its link's port with the lock it names itself under | a put named on a port its link has just left (`RoomSeen`) |

## 3. Why the event tells of readiness and not of a send's end

A send could be left standing with the event in its `OVERLAPPED` instead, as a receive stands on
the port. With the low bit of that event set the send queues no packet, and is then an
operation of the thread that posted it: what is known of the system, not asked of a host yet, is that
it ends with that thread and that its end is written in that thread. A program may put from a thread
that ends right after, and the bytes must go all the same
(`crates/wz-runtime-posix/src/windows/stream.rs` @ `fn what_a_thread_wrote_before_it_ended_goes_out_whole`).
Without the bit the end is written only as the packet is taken, which is the reader's to do. Both put
a thread between the room and the one that waits for it. `WSAEventSelect` with `FD_WRITE` names no
thread and no operation: the send is made in its call, and made again once there is room.

Its signal is owed once for each time a socket is given the event, and once more after a send that
failed for want of room. A put may wait on a link another put filled with a send that did not fail,
which owes nothing: so the event is given to the socket anew at each wait, which the system answers
at once where there is room, and no look of the put's own is needed before it sleeps.

## 4. The counts of the states

The counts in `models.json` are those of a walk of the same steps written by hand outside this
repository, before the judge ran. A count the judge reads otherwise is a difference between that walk
and the module, and is to be looked at before it is recorded.

## 5. Not modelled

Time: a put's end of time may come at any moment while it sleeps, and nothing says how late a thread
runs once it is called. The bell that has every put look again: a mark kept with the lock held and
the timers of the puts named there made due, as a clearing makes them. Two threads that wait for
input at once, as while a session opens: the second waits behind the first. A socket the system would
not associate with the port or give the event, whose waits look. The end of a connection, which the
event tells as well (`FD_CLOSE`), once for each wait: the look after it finds the end, and the wait
goes on for room alone.
