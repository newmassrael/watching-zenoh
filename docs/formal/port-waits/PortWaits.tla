---------------------------- MODULE PortWaits ----------------------------
\* How the threads of one session wait on Windows: the reader for what arrives, and the threads that
\* put for room on their links (`crates/wz-runtime-posix/src/windows/posted/rooms.rs`,
\* `crates/wz-runtime-posix/src/windows/posted.rs`).
\*
\* What arrives is a packet on the session's completion port, and nobody but the reader takes
\* packets. Room is told by one manual-reset EVENT of the port, which one that waits for room gives
\* the socket of its link anew each time it is about to sleep (WSAEventSelect with FD_WRITE): the
\* system signals it at once where there is room, and else once there is. The reader and the puts
\* share the event, so whoever clears it may clear another's signal: the order in which each of them
\* clears, arms and sleeps is what this module is about.
\*
\*   A put whose send found no room arms a timer of its own, takes the lock of the port its link is
\*   on and names itself there; an event found set is cleared with that lock held, and every other
\*   put named there has its timer made due; then it arms its link with the event, lets the lock go
\*   and sleeps on the event and on its timer. Woken, it looks at its link: it sends where there is
\*   room, and goes round again where there is none.
\*   The reader, where it owes a link bytes that link had no room for, clears a set event as a put
\*   does, ties the event to the port once, arms the link and only then sleeps on the port.
\*   A link moved to another port is said to be there with the lock of the port it left held, and
\*   the timers of the puts named on that one are made due.
\*
\* The method is the eventcount (Reed and Kanodia, 1979: read, look, wait) and, for a waiter another
\* may take a signal from, a semaphore of its own (Dijkstra's private semaphore): its timer, which
\* stays due until it wakes. One rule covers every clearing: whoever clears the event makes every
\* other put named on it look again.
\*
\* What it keeps:
\*   NobodyBetween    what arrived is on the reader's own port when the reader sleeps, never in
\*                    the hands of a thread that has yet to run and pass it on;
\*   RoomSeen         no put sleeps while its link has room;
\*   ReaderRoomSeen   the reader does not sleep while a link it owes has room;
\*   Quiet            nobody wakes for nothing in a row more often than once and once for each put;
\*   RoomGoesOn, InputTaken, ReaderSends   under fairness of the threads' own steps, a put whose
\*                    link has room sends again, what arrived is read, and a reader that owes a
\*                    link with room writes to it, or finds another filled it.
\* Each constant that is a part of the protocol can be switched off, and TLC must then find a
\* violation.
\*
\* Taken as given:
\*   The system signals the event a socket was given at once where the socket has room, and else
\*     once there is room, once, whichever thread gave it the event and whether it lives still.
\*   A send that takes its bytes leaves the system owing no signal of its own.
\*   A socket given another event signals the first one no more.
\*   A signal releases every thread asleep on the event, whatever clears the event after.
\*   A tie of an event that is set queues its packet at once, and one of an event that is not set
\*     queues it when the event is signalled, once.
\*   None of them was asked of a Windows host yet.
\*
\* zenoh-pico shares no such wait: on Windows the thread that reads waits in a select of its own
\* (`vendor/zenoh-pico/src/system/windows/network.c` @ `select(0, &read_fds, NULL, NULL, &timeout)`),
\* and a put waits in its own send
\* (`vendor/zenoh-pico/src/link/transport/tcp/tcp_windows.c` @ `send(sock._sock._fd`).
EXTENDS Naturals, FiniteSets

CONSTANTS
    Puts,           \* the threads that put
    Shared,         \* they put to one link, not each to one of its own
    Reader,         \* the thread that reads, and writes to a link of its own what it owes
    Sends,          \* the messages each put has to send (bounds the exploration)
    Owed,           \* the messages the reader owes its link (bounds the exploration)
    Inputs,         \* what arrives (bounds the exploration)
    Moves,          \* the links moved to the second port (bounds the exploration)
    ReaderAlone,    \* a put that waits for room takes nothing off the port
    ArmAnew,        \* the event is given to the socket at each wait, not once
    ClearFirst,     \* a put clears the event before it arms its link, not after
    ClearRings,     \* whoever clears the event makes the other puts named on it look again
    TieFirst,       \* the reader ties the event before it arms its link, not after
    ReaderClears,   \* the reader clears an event whose signal its tie was spent on
    MoveRings,      \* a move makes the puts named on the port it leaves look again
    NameHeld        \* a put reads its link's port with the lock it names itself under

ASSUME /\ {Shared, ReaderAlone, ArmAnew, ClearFirst, ClearRings, TieFirst, ReaderClears, MoveRings,
           NameHeld} \subseteq BOOLEAN
       /\ Reader \notin Puts

VARIABLES
    full,     \* full[l]: the link of l takes no bytes
    asked,    \* asked[l]: the stack owes the event of l a signal
    left,     \* left[t]: the messages the thread t has still to send
    event,    \* event[q]: the event of port q is set
    sig,      \* sig[l]: the port whose event the link signals
    at,       \* at[l]: the port the link is said to be on
    where,    \* where[p]: the port the put is, or was last, named on
    rung,     \* rung[p]: its timer was made due
    pc,       \* pc[p]: where a put is
    came,     \* how many inputs came
    input,    \* one is unread
    port,     \* the packets queued on the reader's port
    tied,     \* the event's next signal queues a packet to the port
    rpc,      \* where the reader is
    idle,     \* history: how often the reader woke since anything was done
    spun,     \* spun[p]: history: how often the put did
    moves     \* the moves left

vars == <<full, asked, left, event, sig, at, where, rung, pc, came, input, port, tied, rpc, idle,
          spun, moves>>

\* The links of the puts, the link of a put, and with them the reader's own.
PutLinks == IF Shared THEN {"shared"} ELSE Puts
Link(p) == IF Shared THEN "shared" ELSE p
Links == PutLinks \cup {Reader}

\* The reader's port, and one a link may be moved to.
Home == 0
Ports == {0, 1}

\* A put named on a port.
Named(p, q) == pc[p] \in {"clear", "sleep", "asleep", "woken"} /\ where[p] = q

None == [p \in Puts |-> 0]
Up(n) == IF n < 5 THEN n + 1 ELSE n

Init ==
    /\ full = [l \in Links |-> TRUE]
    /\ asked = [l \in Links |-> FALSE]
    /\ left = [t \in Puts \cup {Reader} |-> IF t = Reader THEN Owed ELSE Sends]
    /\ event = [q \in Ports |-> FALSE]
    /\ sig = [l \in Links |-> Home]
    /\ at = [l \in Links |-> Home]
    /\ where = [p \in Puts |-> Home]
    /\ rung = [p \in Puts |-> FALSE]
    /\ pc = [p \in Puts |-> "send"]
    /\ came = 0
    /\ input = FALSE
    /\ port = {}
    /\ tied = FALSE
    /\ rpc = "top"
    /\ idle = 0
    /\ spun = None
    /\ moves = Moves

\* Something was done: nobody has woken for nothing since.
Done == idle' = 0 /\ spun' = None
Same == UNCHANGED <<idle, spun>>

-----------------------------------------------------------------------------
\* What a step makes of the event, of where the puts are and of the port, one act upon another.
Now == [event |-> event, rung |-> rung, pc |-> pc, port |-> port, tied |-> tied]
Becomes(now) ==
    /\ event' = now.event /\ rung' = now.rung /\ pc' = now.pc
    /\ port' = now.port /\ tied' = now.tied

\* The event of port q is signalled.
Signal(q, now) ==
    [now EXCEPT
        !.event[q] = TRUE,
        !.pc = [p \in Puts |-> IF now.pc[p] = "asleep" /\ where'[p] = q THEN "woken" ELSE now.pc[p]],
        !.tied = IF q = Home THEN FALSE ELSE now.tied,
        !.port = IF q = Home /\ now.tied THEN now.port \cup {"room"} ELSE now.port]

\* The puts but those of but named on q are made to look again.
Rings(q, but, now) ==
    LET told == {p \in Puts \ but : Named(p, q)} IN
    [now EXCEPT
        !.rung = [p \in Puts |-> IF p \in told THEN TRUE ELSE now.rung[p]],
        !.pc = [p \in Puts |-> IF p \in told /\ pc[p] = "asleep" THEN "woken" ELSE now.pc[p]]]

\* The event of q, where it is set, is cleared by the puts of but.
Clears(q, but, now) ==
    IF ~event[q] THEN now
    ELSE LET cleared == [now EXCEPT !.event[q] = FALSE] IN
         IF ClearRings THEN Rings(q, but, cleared) ELSE cleared

\* Link l is given the event of q: signalled at once where l has room.
Arms(l, q, now) == IF full[l] THEN now ELSE Signal(q, now)
Armed(l, q) ==
    /\ sig' = [sig EXCEPT ![l] = q]
    /\ asked' = [asked EXCEPT ![l] = full[l] /\ (ArmAnew \/ @)]

Come ==
    /\ came < Inputs /\ ~input
    /\ came' = came + 1
    /\ input' = TRUE
    /\ port' = port \cup {"input"}
    /\ Done
    /\ UNCHANGED <<full, asked, left, event, sig, at, where, rung, pc, tied, rpc, moves>>

\* The peer read: there is room, and the stack signals the event where it owes that.
Room(l) ==
    /\ full[l]
    /\ full' = [full EXCEPT ![l] = FALSE]
    /\ asked' = [asked EXCEPT ![l] = FALSE]
    /\ UNCHANGED where
    /\ Becomes(IF asked[l] THEN Signal(sig[l], Now) ELSE Now)
    /\ Done
    /\ UNCHANGED <<left, sig, at, came, input, rpc, moves>>

\* A link of a put is moved, with the lock of the port it leaves held.
Move(l) ==
    /\ moves > 0 /\ at[l] = Home
    /\ moves' = moves - 1
    /\ at' = [at EXCEPT ![l] = 1]
    /\ Becomes(IF MoveRings THEN Rings(Home, {}, Now) ELSE Now)
    /\ Done
    /\ UNCHANGED <<full, asked, left, sig, where, came, input, rpc>>

-----------------------------------------------------------------------------
\* A put.

Send(p) ==
    /\ pc[p] = "send" /\ left[p] > 0
    /\ IF full[Link(p)]
       THEN /\ asked' = [asked EXCEPT ![Link(p)] = @ \/ ~ArmAnew]
            /\ pc' = [pc EXCEPT ![p] = "ask"]
            /\ Same
            /\ UNCHANGED <<full, left>>
       ELSE /\ left' = [left EXCEPT ![p] = @ - 1]
            /\ \E now \in BOOLEAN : full' = [full EXCEPT ![Link(p)] = now]
            /\ Done
            /\ UNCHANGED <<asked, pc>>
    /\ UNCHANGED <<event, sig, at, where, rung, came, input, port, tied, rpc, moves>>

Found(p) ==
    /\ ~NameHeld /\ pc[p] = "ask"
    /\ where' = [where EXCEPT ![p] = at[Link(p)]]
    /\ pc' = [pc EXCEPT ![p] = "found"]
    /\ Same
    /\ UNCHANGED <<full, asked, left, event, sig, at, rung, came, input, port, tied, rpc, moves>>

\* With the lock held: its timer armed anew, it names itself on the port of its link and arms that.
Ask(p) ==
    /\ pc[p] = IF NameHeld THEN "ask" ELSE "found"
    /\ LET q == IF NameHeld THEN at[Link(p)] ELSE where[p]
           then == IF ClearFirst THEN "sleep" ELSE "clear"
           now == [Now EXCEPT !.rung[p] = FALSE, !.pc[p] = then] IN
       /\ where' = [where EXCEPT ![p] = q]
       /\ Armed(Link(p), q)
       /\ Becomes(Arms(Link(p), q, IF ClearFirst THEN Clears(q, {p}, now) ELSE now))
    /\ Same
    /\ UNCHANGED <<full, left, at, came, input, rpc, moves>>

Clear(p) ==
    /\ pc[p] = "clear"
    /\ UNCHANGED where
    /\ Becomes(Clears(where[p], {p}, [Now EXCEPT !.pc[p] = "sleep"]))
    /\ Same
    /\ UNCHANGED <<full, asked, left, sig, at, came, input, rpc, moves>>

Sleep(p) ==
    /\ pc[p] = "sleep"
    /\ pc' = [pc EXCEPT ![p] = IF event[where[p]] \/ rung[p] THEN "woken" ELSE "asleep"]
    /\ Same
    /\ UNCHANGED <<full, asked, left, event, sig, at, where, rung, came, input, port, tied, rpc,
                   moves>>

Wake(p) ==
    /\ \/ /\ pc[p] = "woken"
          /\ spun' = [spun EXCEPT ![p] = Up(@)]
          /\ UNCHANGED port
       \* One that waits on the port as well takes what is there, the reader's too.
       \/ /\ ~ReaderAlone /\ pc[p] = "asleep" /\ port # {}
          /\ port' = {}
          /\ UNCHANGED spun
    /\ pc' = [pc EXCEPT ![p] = "look"]
    /\ UNCHANGED <<full, asked, left, event, sig, at, where, rung, came, input, tied, rpc, idle,
                   moves>>

Look(p) ==
    /\ pc[p] = "look"
    /\ pc' = [pc EXCEPT ![p] = IF full[Link(p)] THEN "ask" ELSE "send"]
    /\ Same
    /\ UNCHANGED <<full, asked, left, event, sig, at, where, rung, came, input, port, tied, rpc,
                   moves>>

PutStep(p) == Send(p) \/ Found(p) \/ Ask(p) \/ Clear(p) \/ Sleep(p) \/ Wake(p) \/ Look(p)

\* A put's time is over: it gives its message up.
Expire(p) ==
    /\ pc[p] = "asleep"
    /\ left' = [left EXCEPT ![p] = @ - 1]
    /\ pc' = [pc EXCEPT ![p] = "send"]
    /\ Done
    /\ UNCHANGED <<full, asked, event, sig, at, where, rung, came, input, port, tied, rpc, moves>>

-----------------------------------------------------------------------------
\* The reader.

Owes == left[Reader] > 0
Waits == \E p \in Puts : pc[p] = "asleep"

Top ==
    /\ rpc = "top"
    /\ \/ /\ input
          /\ input' = FALSE
          /\ Done
          /\ UNCHANGED <<full, left, rpc>>
       \/ /\ ~input /\ Owes /\ ~full[Reader]
          /\ left' = [left EXCEPT ![Reader] = @ - 1]
          /\ \E now \in BOOLEAN : full' = [full EXCEPT ![Reader] = now]
          /\ Done
          /\ UNCHANGED <<input, rpc>>
       \/ /\ ~input /\ Owes /\ full[Reader]
          /\ rpc' = IF TieFirst THEN "tie" ELSE "arm"
          /\ Same
          /\ UNCHANGED <<full, left, input>>
       \/ /\ ~input /\ ~Owes
          /\ rpc' = "look"
          /\ Same
          /\ UNCHANGED <<full, left, input>>
    /\ UNCHANGED <<asked, event, sig, at, where, rung, pc, came, port, tied, moves>>

\* A tie that stands is left. One made first clears a set event; one of an event left set, or set by
\* now, is spent at once.
Ties ==
    IF tied THEN Now
    ELSE LET now == IF ReaderClears THEN Clears(Home, {}, Now) ELSE Now IN
         IF now.event[Home] THEN [now EXCEPT !.port = @ \cup {"room"}]
         ELSE [now EXCEPT !.tied = TRUE]

Tie ==
    /\ rpc = "tie"
    /\ rpc' = "look"
    /\ UNCHANGED where
    /\ Armed(Reader, Home)
    /\ Becomes(Arms(Reader, Home, Ties))
    /\ Same
    /\ UNCHANGED <<full, left, at, came, input, moves>>

\* The two the other way round.
ArmThenTie ==
    /\ rpc \in {"arm", "late"}
    /\ UNCHANGED where
    /\ IF rpc = "arm"
       THEN rpc' = "late" /\ Armed(Reader, Home) /\ Becomes(Arms(Reader, Home, Now))
       ELSE rpc' = "look" /\ Becomes(Ties) /\ UNCHANGED <<sig, asked>>
    /\ Same
    /\ UNCHANGED <<full, left, at, came, input, moves>>

ReaderLook ==
    /\ rpc = "look"
    /\ rpc' = IF input THEN "top"
              ELSE IF ~ReaderAlone /\ Waits THEN "behind"
              ELSE "asleep"
    /\ Same
    /\ UNCHANGED <<full, asked, left, event, sig, at, where, rung, pc, came, input, port, tied,
                   moves>>

ReaderWakes ==
    /\ \/ rpc = "asleep" /\ port # {} /\ port' = {} /\ idle' = Up(idle)
       \/ rpc = "behind" /\ ~Waits /\ UNCHANGED <<port, idle>>
    /\ rpc' = "top"
    /\ UNCHANGED <<full, asked, left, event, sig, at, where, rung, pc, came, input, tied, spun,
                   moves>>

ReaderStep == Top \/ Tie \/ ArmThenTie \/ ReaderLook \/ ReaderWakes

-----------------------------------------------------------------------------
Next ==
    \/ Come \/ ReaderStep
    \/ \E l \in Links : Room(l)
    \/ \E l \in PutLinks : Move(l)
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

RoomSeen == \A p \in Puts : ~full[Link(p)] => pc[p] # "asleep"

ReaderRoomSeen == rpc = "asleep" /\ Owes /\ ~full[Reader] => port # {}

Quiet == LET most == Cardinality(Puts) + 1 IN idle <= most /\ \A p \in Puts : spun[p] <= most

RoomGoesOn == \A p \in Puts : (pc[p] = "asleep" /\ ~full[Link(p)]) ~> (pc[p] = "send")

InputTaken == input ~> ~input

ReaderSends == \A n \in 1..Owed :
    (left[Reader] = n /\ ~full[Reader]) ~> (left[Reader] < n \/ full[Reader])
=============================================================================
