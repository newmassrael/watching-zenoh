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
| `ArmAnew` | the socket is given the event at each wait | a put that sleeps on a link another put filled with a send that was taken, which the system owes no signal (`RoomSeen`) |
| `ClearFirst` | a put clears the event, then gives it to its socket | room told at once and cleared unseen (`RoomSeen`) |
| `ClearRings` | whoever clears the event makes the other puts named on it look again | a put that sleeps past the signal of its own link (`RoomSeen`) |
| `TieFirst` | the reader ties the event to its port, then gives it to its socket | room told between the two, and cleared by a put (`ReaderRoomSeen`) |
| `ReaderClears` | the reader clears an event its tie was spent on | a reader that takes a signal left over for a false one of its own link (`Trusted`) |
| `MoveRings` | a link moved to another port makes the puts named on the first look again | a put asleep on an event its link signals no more, once another put armed it (`RoomSeen`) |
| `Doubts` | a link the event told of with no room there is given it no more, and looked at each millisecond | a put woken over and over by the event it gives a full link (`Quiet`) |
| `NameHeld` | a put reads its link's port with the lock it names itself under | a put named on a port its link has just left (`RoomSeen`) |

## 3. Why the event tells of readiness and not of a send's end

A send could be left standing with the event in its `OVERLAPPED` instead, as a receive stands on
the port. With the low bit of that event set the send queues no packet, and is then an
operation of the thread that posted it: it is cancelled as that thread ends, as a host (10.0.26300)
answered, and what is known of the system, not asked, is that its end is written in that thread. A
program may put from a thread
that ends right after, and the bytes must go all the same
(`crates/wz-runtime-posix/src/windows/stream.rs` @ `fn what_a_thread_wrote_before_it_ended_goes_out_whole`).
Without the bit the end is written only as the packet is taken, which is the reader's to do. Both put
a thread between the room and the one that waits for it. `WSAEventSelect` with `FD_WRITE` names no
thread and no operation: the send is made in its call, and made again once there is room.

Its signal is owed once after a send the system refused for want of room, and a socket given the event
anew is answered at once unless such a send stands since it was filled. A put may wait on a link
another put filled with a send that was taken, which owes nothing: so the event is given to the socket
anew at each wait. Where there is room it is signalled at once, and no look of the put's own is needed
before it sleeps.

It is signalled at once as well on a link that is full, where the send that filled it was taken whole:
a host (10.0.26300) answered so for a stream filled to its last byte. The signal comes too early there
and never too late, so no room is missed; but a put that went round on it would do so for as long as the
link is full. The event is therefore a hint and the look at the link the truth: a link the event told of
falsely is looked at each millisecond for the rest of that wait, and given the event no more. A wait that
is told of readiness by level, as the system's own poll of a socket's state underneath `select` is
(`IOCTL_AFD_POLL`), would need no such rule. It is not a documented interface.

## 4. The counts of the states

The counts in `models.json` are those of a walk of the same steps written by hand outside this
repository, before the judge ran. A count the judge reads otherwise is a difference between that walk
and the module, and is to be looked at before it is recorded.

## 5. Not modelled

Time: a put's end of time may come at any moment while it sleeps, and nothing says how late a thread
runs once it is called. The bell that has every put look again: a mark kept with the lock held and
the alarms of the puts named there rung, as a clearing rings them. Two threads that wait for
input at once, as while a session opens: the second waits behind the first. A socket the system would
not associate with the port or give the event, whose waits look. The end of a connection, which the
event tells as well (`FD_CLOSE`), once for each wait: the look after it finds the end, and the wait
goes on for room alone. A wait of several links, of which one is told of falsely: each of them full at
the look is looked at from then on, those the system told the truth of too, which finds their room later
by a millisecond at most.
