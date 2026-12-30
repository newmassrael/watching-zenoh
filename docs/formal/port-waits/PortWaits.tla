---------------------------- MODULE PortWaits ----------------------------
\* How the threads of one session wait on Windows: the reader for what arrives, and the threads that
\* put for room on their links. Written before any code of it: a build holds today the form in which
\* one thread at a time takes what is on the session's port and hands the others' to them
\* (`crates/wz-runtime-posix/src/windows/posted.rs` @ `pub(crate) fn wait_room(`),
\* which is ReaderAlone taken out below.
\*
\* What arrives is a packet on the session's completion port, and nobody but the reader takes
\* packets. Room is told by one manual-reset EVENT of the port: a send that found its link full
\* leaves the stack owing one signal of that event when there is room (WSAEventSelect with
\* FD_WRITE). The reader and the puts share the event, so whoever clears it may clear another's
\* signal: the order in which each of them clears, looks and sleeps is what this module is about.
\*
\*   A put whose send found no room takes the lock of the room waits. Where nobody leads, it leads:
\*   it clears the event, lets the lock go, looks at its link again and sleeps on the event and on
\*   a timer of its own. Where one leads, it looks with the lock held and sleeps behind the leader.
\*   A leader that wakes, or whose time is over, gives the lead up and wakes them all, and each
\*   sends again.
\*   The reader, where it owes a link bytes that link had no room for, ties the event to the port
\*   once, with the same lock held, looks at the link and only then sleeps on the port. Where the
\*   event was set already, the tie is spent on that signal at once, and the reader clears the
\*   event for the next one. A leader standing meanwhile may be between its look and its sleep, so
\*   the reader first makes the leader's own timer due.
\*
\* The method is the eventcount (Reed and Kanodia, 1979: read, look, wait) with one leader
\* (Schmidt's leader and followers) and, for the one waiter another may take a signal from, a
\* semaphore of its own (Dijkstra's private semaphore): its timer, which stays due until it wakes.
\*
\* What it keeps:
\*   NobodyBetween    what arrived is on the reader's own port when the reader sleeps, never in
\*                    the hands of a thread that has yet to run and pass it on;
\*   RoomSeen         no put sleeps while its link has room, but one whose leader is called;
\*   ReaderRoomSeen   the reader does not sleep while a link it owes has room;
\*   Quiet            the reader wakes for nothing at most twice in a row;
\*   RoomGoesOn, InputTaken, ReaderSends   under fairness of the threads' own steps, a put whose
\*                    link has room sends again, what arrived is read, and a reader that owes a
\*                    link with room writes to it.
\* Each constant that is a part of the protocol can be switched off, and TLC must then find a
\* violation.
\*
\* Taken as given:
\*   The system signals the event of a socket once after a send on it failed for want of room, once
\*     there is room, whichever thread made the send and whether it lives still.
\*   A signal releases every thread asleep on the event, whatever clears the event after.
\*   A tie of an event that is set queues its packet at once, and one of an event that is not set
\*     queues it when the event is signalled, once.
\*   None of the three was asked of a Windows host yet; a design that stands on them is built only
\*   once they were.
\*
\* zenoh-pico shares no such wait: on Windows the thread that reads waits in a select of its own
\* (`vendor/zenoh-pico/src/system/windows/network.c` @ `select(0, &read_fds, NULL, NULL, &timeout)`),
\* and a put waits in its own send
\* (`vendor/zenoh-pico/src/link/transport/tcp/tcp_windows.c` @ `send(sock._sock._fd`).
EXTENDS Naturals, FiniteSets

CONSTANTS
    Puts,           \* the threads that put, each to a link of its own
    Reader,         \* the thread that reads, and writes to a link of its own what it owes
    None,           \* nobody leads
    Sends,          \* the messages each has to send (bounds the exploration)
    Inputs,         \* what arrives (bounds the exploration)
    ReaderAlone,    \* a put that waits for room takes nothing off the port
    OneLeads,       \* one put at a time waits on the event, the others behind it
    ClearFirst,     \* a leader clears the event before it looks, not after
    FollowerLooks,  \* a put that finds a leader looks, with the lock held, before it sleeps
    HandOn,         \* a leader that leaves wakes those behind it
    TieFirst,       \* the reader ties the event before it looks, not after
    ReaderClears,   \* the reader clears an event whose signal its tie was spent on
    RingFirst       \* and makes a leader's timer due with it

ASSUME /\ {ReaderAlone, OneLeads, ClearFirst, FollowerLooks, HandOn, TieFirst, ReaderClears,
           RingFirst} \subseteq BOOLEAN
       /\ Reader \notin Puts /\ None \notin Puts

VARIABLES
    full,     \* full[l]: the link of l takes no bytes
    asked,    \* asked[l]: a send on it failed, and the stack owes the event a signal
    left,     \* left[l]: the messages l has still to send
    event,    \* the event is set
    lead,     \* the put that waits on the event, or None
    rung,     \* the leader's timer was made due
    pc,       \* pc[p]: where a put is
    came,     \* how many inputs came
    input,    \* one is unread
    port,     \* the packets queued on the port
    tied,     \* the event's next signal queues a packet to the port
    rpc,      \* where the reader is
    idle      \* history: how often the reader woke since anything was done

vars == <<full, asked, left, event, lead, rung, pc, came, input, port, tied, rpc, idle>>

Links == Puts \cup {Reader}

Init ==
    /\ full = [l \in Links |-> TRUE]
    /\ asked = [l \in Links |-> FALSE]
    /\ left = [l \in Links |-> Sends]
    /\ event = FALSE
    /\ lead = None
    /\ rung = FALSE
    /\ pc = [p \in Puts |-> "send"]
    /\ came = 0
    /\ input = FALSE
    /\ port = {}
    /\ tied = FALSE
    /\ rpc = "top"
    /\ idle = 0

-----------------------------------------------------------------------------
\* The network.

Come ==
    /\ came < Inputs /\ ~input
    /\ came' = came + 1
    /\ input' = TRUE
    /\ port' = port \cup {"input"}
    /\ idle' = 0
    /\ UNCHANGED <<full, asked, left, event, lead, rung, pc, tied, rpc>>

\* The peer read: there is room, and the stack signals the event where it owes that.
Room(l) ==
    /\ full[l]
    /\ full' = [full EXCEPT ![l] = FALSE]
    /\ asked' = [asked EXCEPT ![l] = FALSE]
    /\ IF asked[l]
       THEN /\ event' = TRUE
            /\ pc' = [p \in Puts |-> IF pc[p] = "asleep" THEN "woken" ELSE pc[p]]
            /\ tied' = FALSE
            /\ port' = IF tied THEN port \cup {"room"} ELSE port
       ELSE UNCHANGED <<event, pc, tied, port>>
    /\ idle' = 0
    /\ UNCHANGED <<left, lead, rung, came, input, rpc>>

-----------------------------------------------------------------------------
\* A put.

Goes(p, to) == pc' = [pc EXCEPT ![p] = to]

Send(p) ==
    /\ pc[p] = "send" /\ left[p] > 0
    /\ IF full[p]
       THEN /\ asked' = [asked EXCEPT ![p] = TRUE]
            /\ Goes(p, "ask")
            /\ UNCHANGED <<full, left>>
       ELSE /\ left' = [left EXCEPT ![p] = @ - 1]
            /\ \E now \in BOOLEAN : full' = [full EXCEPT ![p] = now]
            /\ UNCHANGED <<asked, pc>>
    /\ UNCHANGED <<event, lead, rung, came, input, port, tied, rpc>>

\* With the lock held: it leads, or it looks and sleeps behind the leader.
Ask(p) ==
    /\ pc[p] = "ask"
    /\ IF lead = None \/ ~OneLeads
       THEN /\ lead' = IF OneLeads THEN p ELSE None
            /\ rung' = FALSE
            /\ event' = IF ClearFirst THEN FALSE ELSE event
            /\ Goes(p, "look")
       ELSE /\ Goes(p, IF FollowerLooks /\ ~full[p] THEN "send" ELSE "behind")
            /\ UNCHANGED <<lead, rung, event>>
    /\ UNCHANGED <<full, asked, left, came, input, port, tied, rpc>>

\* The lead is given up, and those behind it look again.
Leave(p) ==
    /\ lead' = IF lead = p THEN None ELSE lead
    /\ rung' = IF lead = p THEN FALSE ELSE rung
    /\ pc' = [q \in Puts |-> IF q = p \/ (HandOn /\ pc[q] = "behind") THEN "send" ELSE pc[q]]
    /\ rpc' = IF rpc = "behind" THEN "top" ELSE rpc

Look(p) ==
    /\ pc[p] = "look"
    /\ IF full[p]
       THEN /\ Goes(p, IF ClearFirst THEN "sleep" ELSE "clear")
            /\ UNCHANGED <<lead, rung, rpc>>
       ELSE Leave(p)
    /\ UNCHANGED <<full, asked, left, event, came, input, port, tied>>

Clear(p) ==
    /\ pc[p] = "clear"
    /\ event' = FALSE
    /\ Goes(p, "sleep")
    /\ UNCHANGED <<full, asked, left, lead, rung, came, input, port, tied, rpc>>

Sleep(p) ==
    /\ pc[p] = "sleep"
    /\ Goes(p, IF event \/ rung THEN "woken" ELSE "asleep")
    /\ UNCHANGED <<full, asked, left, event, lead, rung, came, input, port, tied, rpc>>

Wake(p) ==
    /\ \/ pc[p] = "woken" /\ UNCHANGED port
       \* A leader that waits on the port as well takes what is there, the reader's too.
       \/ ~ReaderAlone /\ pc[p] = "asleep" /\ port # {} /\ port' = {}
    /\ Leave(p)
    /\ UNCHANGED <<full, asked, left, event, came, input, tied>>

PutStep(p) ==
    /\ Send(p) \/ Ask(p) \/ Look(p) \/ Clear(p) \/ Sleep(p) \/ Wake(p)
    /\ idle' = 0

\* A put's time is over: it gives its message up, and the lead with it.
Expire(p) ==
    /\ pc[p] \in {"asleep", "behind"}
    /\ left' = [left EXCEPT ![p] = @ - 1]
    /\ IF lead = p \/ ~OneLeads
       THEN Leave(p)
       ELSE Goes(p, "send") /\ UNCHANGED <<lead, rung, rpc>>
    /\ idle' = 0
    /\ UNCHANGED <<full, asked, event, came, input, port, tied>>

-----------------------------------------------------------------------------
\* The reader.

Owes == left[Reader] > 0

Top ==
    /\ rpc = "top"
    /\ \/ /\ input
          /\ input' = FALSE
          /\ idle' = 0
          /\ UNCHANGED <<full, asked, left, rpc>>
       \/ /\ ~input /\ Owes /\ ~full[Reader]
          /\ left' = [left EXCEPT ![Reader] = @ - 1]
          /\ \E now \in BOOLEAN : full' = [full EXCEPT ![Reader] = now]
          /\ idle' = 0
          /\ UNCHANGED <<asked, input, rpc>>
       \/ /\ ~input /\ Owes /\ full[Reader]
          /\ asked' = [asked EXCEPT ![Reader] = TRUE]
          /\ rpc' = IF TieFirst THEN "tie" ELSE "look"
          /\ UNCHANGED <<full, left, input, idle>>
       \/ /\ ~input /\ ~Owes
          /\ rpc' = "look"
          /\ UNCHANGED <<full, asked, left, input, idle>>
    /\ UNCHANGED <<event, lead, rung, pc, came, port, tied>>

\* With the lock held. A tie that stands is left; one of an event set already is spent at once.
Tie ==
    /\ rpc \in {"tie", "late"}
    /\ rpc' = IF rpc = "tie" THEN "look" ELSE "asleep"
    /\ IF tied THEN UNCHANGED <<event, rung, port, tied>>
       ELSE IF ~event THEN tied' = TRUE /\ UNCHANGED <<event, rung, port>>
       ELSE /\ port' = port \cup {"room"}
            /\ event' = IF ReaderClears THEN FALSE ELSE event
            /\ rung' = IF ReaderClears /\ RingFirst /\ lead # None THEN TRUE ELSE rung
            /\ UNCHANGED tied
    /\ UNCHANGED <<full, asked, left, lead, pc, came, input, idle>>

ReaderLook ==
    /\ rpc = "look"
    /\ rpc' = IF input \/ (Owes /\ ~full[Reader]) THEN "top"
              ELSE IF Owes /\ ~TieFirst THEN "late"
              ELSE IF ~ReaderAlone /\ lead # None THEN "behind"
              ELSE "asleep"
    /\ UNCHANGED <<full, asked, left, event, lead, rung, pc, came, input, port, tied, idle>>

ReaderWakes ==
    /\ rpc = "asleep" /\ port # {}
    /\ port' = {}
    /\ rpc' = "top"
    /\ idle' = IF idle < 4 THEN idle + 1 ELSE idle
    /\ UNCHANGED <<full, asked, left, event, lead, rung, pc, came, input, tied>>

ReaderStep == Top \/ Tie \/ ReaderLook \/ ReaderWakes

-----------------------------------------------------------------------------
Next ==
    \/ Come \/ ReaderStep
    \/ \E l \in Links : Room(l)
    \/ \E p \in Puts : PutStep(p) \/ Expire(p)

Spec == Init /\ [][Next]_vars

\* Each thread runs. Neither the peer's reading nor the end of a put's time is owed.
LiveSpec ==
    /\ Spec
    /\ WF_vars(ReaderStep)
    /\ \A p \in Puts : WF_vars(PutStep(p))

-----------------------------------------------------------------------------
NobodyBetween == input => /\ rpc # "behind"
                          /\ rpc = "asleep" => "input" \in port

Called == lead # None /\ (event \/ rung \/ pc[lead] = "woken")

RoomSeen == \A p \in Puts : ~full[p] => /\ pc[p] # "asleep"
                                        /\ pc[p] = "behind" => Called

ReaderRoomSeen == rpc = "asleep" /\ Owes /\ ~full[Reader] => port # {}

Quiet == idle <= 2

RoomGoesOn == \A p \in Puts :
    (pc[p] \in {"asleep", "behind"} /\ ~full[p]) ~> (pc[p] = "send")

InputTaken == input ~> ~input

ReaderSends == \A n \in 1..Sends :
    (left[Reader] = n /\ ~full[Reader]) ~> (left[Reader] < n)
=============================================================================
