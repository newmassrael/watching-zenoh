---------------------------- MODULE PortWaits ----------------------------
\* How the threads of one session wait on Windows: the reader for what arrives, and the threads that
\* put for room on their links (`crates/wz-runtime-posix/src/windows/posted/rooms.rs`,
\* `crates/wz-runtime-posix/src/windows/posted.rs`).
\*
\* What arrives is a packet on the session's completion port, and nobody but the reader takes
\* packets. Room is told by one manual-reset EVENT of the port, which one that waits for room gives
\* the socket of its link anew each time it is about to sleep (WSAEventSelect with FD_WRITE): the
\* system signals it at once where there is room, and else once there is; and at once too where
\* there is none, if no send was refused since the link was last filled. The reader and the puts
\* share the event, so whoever clears it may clear another's signal: the order in which each of them
\* clears, arms and sleeps is what this module is about.
\*
\*   A put whose send found no room has an alarm of its own, takes the lock of the port its link is
\*   on and names itself there; an event found set is cleared with that lock held, and every other
\*   put named there has its alarm rung; then it arms its link with the event, lets the lock go
\*   and sleeps on the event and on its alarm. Woken, it looks at its link: it sends where there is
\*   room, and goes round again where there is none. Where the event is set as one that went round
\*   before gives it, and the look finds no room, the system has told of room there is not: that
\*   put gives its link the event no more and looks at it each millisecond, until it sends.
\*   The reader, where it owes a link bytes that link had no room for, clears a set event as a put
\*   does, ties the event to the port once, arms the link and only then sleeps on the port; told
\*   falsely of room, it looks at the link as such a put does.
\*   A link moved to another port is said to be there with the lock of the port it left held, and
\*   the puts named on that one are rung.
\*
\* The method is the eventcount (Reed and Kanodia, 1979: read, look, wait) and, for a waiter another
\* may take a signal from, a semaphore of its own (Dijkstra's private semaphore): its alarm, whose
\* ring stays until it wakes. One rule covers every clearing: whoever clears the event makes every
\* other put named on it look again.
\*
\* What it keeps:
\*   NobodyBetween    what arrived is on the reader's own port when the reader sleeps, never in
\*                    the hands of a thread that has yet to run and pass it on;
\*   RoomSeen         no put sleeps while its link has room;
\*   ReaderRoomSeen   the reader does not sleep while a link it owes has room;
\*   Quiet            nobody wakes for nothing in a row more often than twice and once for each put,
\*                    the looks a put or the reader makes at its own pace aside;
\*   Trusted          a link is looked at each millisecond for no signal but one the system gave of
\*                    that link with no room there;
\*   RoomGoesOn, InputTaken, ReaderSends   under fairness of the threads' own steps, a put whose
\*                    link has room sends again, what arrived is read, and a reader that owes a
\*                    link with room writes to it, or finds another filled it.
\* Each constant that is a part of the protocol can be switched off, and TLC must then find a
\* violation.
\*
\* Taken as given:
\*   The system signals the event a socket was given at once where the socket has room, and else
\*     once there is room, once, whichever thread gave it the event and whether it lives still. What
\*     it goes by is a send it refused: a socket filled by one it took whole is told of as having
\*     room.
\*   A socket given another event signals the first one no more.
\*   A signal releases every thread asleep on the event, whatever clears the event after.
\*   A tie of an event that is set queues its packet at once, and one of an event that is not set
\*     queues it when the event is signalled, once.
\*   All but the release, which the system's manual promises of a manual-reset event, was asked of a
\*     Windows host (10.0.26300) and answered so.
\*   No other socket's signal comes between the event given and the look at it that follows with the
\*     lock held. One that does has the link looked at each millisecond for the rest of that wait,
\*     which is late by no more than that.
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
    Doubts,         \* a link the event told of with no room there is looked at, not given it
    NameHeld        \* a put reads its link's port with the lock it names itself under

ASSUME /\ {Shared, ReaderAlone, ArmAnew, ClearFirst, ClearRings, TieFirst, ReaderClears, MoveRings,
           Doubts, NameHeld} \subseteq BOOLEAN
       /\ Reader \notin Puts

VARIABLES
    full,     \* full[l]: the link of l takes no bytes
    asked,    \* asked[l]: the stack owes the event of l a signal
    refused,  \* refused[l]: a send was refused since l was last filled
    left,     \* left[t]: the messages the thread t has still to send
    event,    \* event[q]: the event of port q is set
    sig,      \* sig[l]: the port whose event the link signals
    at,       \* at[l]: the port the link is said to be on
    where,    \* where[p]: the port the put is, or was last, named on
    rung,     \* rung[p]: its alarm was rung
    pc,       \* pc[p]: where a put is
    doubt,    \* doubt[p]: 1 once a look found nothing, 2 once the event told of room there was not
    came,     \* how many inputs came
    input,    \* one is unread
    port,     \* the packets queued on the reader's port
    tied,     \* the event's next signal queues a packet to the port
    rpc,      \* where the reader is
    rdoubt,   \* as doubt, the reader's of its link
    idle,     \* history: how often the reader woke since anything was done
    spun,     \* spun[p]: history: how often the put did
    moves,    \* the moves left
    misled    \* history: a link was doubted for a signal that was not of it

vars == <<full, asked, refused, left, event, sig, at, where, rung, pc, doubt, came, input, port,
          tied, rpc, rdoubt, idle, spun, moves, misled>>

\* The links of the puts, the link of a put, and with them the reader's own.
PutLinks == IF Shared THEN {"shared"} ELSE Puts
Link(p) == IF Shared THEN "shared" ELSE p
Links == PutLinks \cup {Reader}

\* The reader's port, and one a link may be moved to.
Home == 0
Ports == {0, 1}

\* A put named on a port.
Named(p, q) == pc[p] \in {"clear", "sleep", "asleep", "woken", "told"} /\ where[p] = q

None == [p \in Puts |-> 0]
Most == Cardinality(Puts) + 2
Up(n) == IF n <= Most THEN n + 1 ELSE n
Max(a, b) == IF a < b THEN b ELSE a

Init ==
    /\ full = [l \in Links |-> TRUE]
    /\ asked = [l \in Links |-> FALSE]
    /\ refused = [l \in Links |-> FALSE]
    /\ left = [t \in Puts \cup {Reader} |-> IF t = Reader THEN Owed ELSE Sends]
    /\ event = [q \in Ports |-> FALSE]
    /\ sig = [l \in Links |-> Home]
    /\ at = [l \in Links |-> Home]
    /\ where = [p \in Puts |-> Home]
    /\ rung = [p \in Puts |-> FALSE]
    /\ pc = [p \in Puts |-> "send"]
    /\ doubt = None
    /\ came = 0
    /\ input = FALSE
    /\ port = {}
    /\ tied = FALSE
    /\ rpc = "top"
    /\ rdoubt = 0
    /\ idle = 0
    /\ spun = None
    /\ moves = Moves
    /\ misled = FALSE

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

\* Link l is given the event of q: signalled at once where the system takes l to have room. Given
\* once alone, before the first step, it is not given here.
Tells(l) == ~full[l] \/ ~refused[l]
Arms(l, q, now) == IF ArmAnew /\ Tells(l) THEN Signal(q, now) ELSE now
Armed(l, q) ==
    IF ArmAnew
    THEN /\ sig' = [sig EXCEPT ![l] = q]
         /\ asked' = [asked EXCEPT ![l] = ~Tells(l)]
    ELSE UNCHANGED <<sig, asked>>

\* One that went round before finds the event of q set as it gave it to l.
Told(doubts, q, now) == Doubts /\ doubts = 1 /\ now.event[q]
Misled(l, told) == misled' = (misled \/ (told /\ ~Tells(l)))

Come ==
    /\ came < Inputs /\ ~input
    /\ came' = came + 1
    /\ input' = TRUE
    /\ port' = port \cup {"input"}
    /\ Done
    /\ UNCHANGED <<full, asked, refused, left, event, sig, at, where, rung, pc, doubt, tied, rpc,
                   rdoubt, moves, misled>>

\* The peer read: there is room, and the stack signals the event where it owes that.
Room(l) ==
    /\ full[l]
    /\ full' = [full EXCEPT ![l] = FALSE]
    /\ asked' = [asked EXCEPT ![l] = FALSE]
    /\ refused' = [refused EXCEPT ![l] = FALSE]
    /\ UNCHANGED where
    /\ Becomes(IF asked[l] THEN Signal(sig[l], Now) ELSE Now)
    /\ Done
    /\ UNCHANGED <<left, sig, at, doubt, came, input, rpc, rdoubt, moves, misled>>

\* A link of a put is moved, with the lock of the port it leaves held.
Move(l) ==
    /\ moves > 0 /\ at[l] = Home
    /\ moves' = moves - 1
    /\ at' = [at EXCEPT ![l] = 1]
    /\ Becomes(IF MoveRings THEN Rings(Home, {}, Now) ELSE Now)
    /\ Done
    /\ UNCHANGED <<full, asked, refused, left, sig, where, doubt, came, input, rpc, rdoubt, misled>>

-----------------------------------------------------------------------------
\* A put.

Send(p) ==
    /\ pc[p] = "send" /\ left[p] > 0
    /\ IF full[Link(p)]
       THEN /\ asked' = [asked EXCEPT ![Link(p)] = @ \/ ~ArmAnew]
            /\ refused' = [refused EXCEPT ![Link(p)] = TRUE]
            /\ pc' = [pc EXCEPT ![p] = "ask"]
            /\ Same
            /\ UNCHANGED <<full, left>>
       ELSE /\ left' = [left EXCEPT ![p] = @ - 1]
            /\ \E now \in BOOLEAN : full' = [full EXCEPT ![Link(p)] = now]
            /\ refused' = [refused EXCEPT ![Link(p)] = FALSE]
            /\ Done
            /\ UNCHANGED <<asked, pc>>
    /\ UNCHANGED <<event, sig, at, where, rung, doubt, came, input, port, tied, rpc, rdoubt, moves,
                   misled>>

Found(p) ==
    /\ ~NameHeld /\ pc[p] = "ask"
    /\ where' = [where EXCEPT ![p] = at[Link(p)]]
    /\ pc' = [pc EXCEPT ![p] = "found"]
    /\ Same
    /\ UNCHANGED <<full, asked, refused, left, event, sig, at, rung, doubt, came, input, port, tied,
                   rpc, rdoubt, moves, misled>>

\* With the lock held: it names itself on the port of its link and arms that.
Ask(p) ==
    /\ pc[p] = IF NameHeld THEN "ask" ELSE "found"
    /\ doubt[p] # 2
    /\ LET q == IF NameHeld THEN at[Link(p)] ELSE where[p]
           then == IF ClearFirst THEN "sleep" ELSE "clear"
           now == [Now EXCEPT !.rung[p] = FALSE, !.pc[p] = then] IN
       /\ where' = [where EXCEPT ![p] = q]
       /\ Armed(Link(p), q)
       /\ LET given == Arms(Link(p), q, IF ClearFirst THEN Clears(q, {p}, now) ELSE now)
              told == Told(doubt[p], q, given) IN
          /\ Becomes(IF told THEN [given EXCEPT !.pc[p] = "told"] ELSE given)
          /\ Misled(Link(p), told)
    /\ Same
    /\ UNCHANGED <<full, refused, left, at, doubt, came, input, rpc, rdoubt, moves>>

\* One in doubt of the event sleeps for its look alone.
AskTimed(p) ==
    /\ pc[p] = IF NameHeld THEN "ask" ELSE "found"
    /\ doubt[p] = 2
    /\ where' = [where EXCEPT ![p] = IF NameHeld THEN at[Link(p)] ELSE @]
    /\ rung' = [rung EXCEPT ![p] = FALSE]
    /\ pc' = [pc EXCEPT ![p] = "timed"]
    /\ Same
    /\ UNCHANGED <<full, asked, refused, left, event, sig, at, doubt, came, input, port, tied, rpc,
                   rdoubt, moves, misled>>

Clear(p) ==
    /\ pc[p] = "clear"
    /\ UNCHANGED where
    /\ Becomes(Clears(where[p], {p}, [Now EXCEPT !.pc[p] = "sleep"]))
    /\ Same
    /\ UNCHANGED <<full, asked, refused, left, sig, at, doubt, came, input, rpc, rdoubt, moves,
                   misled>>

Sleep(p) ==
    /\ pc[p] = "sleep"
    /\ pc' = [pc EXCEPT ![p] = IF event[where[p]] \/ rung[p] THEN "woken" ELSE "asleep"]
    /\ Same
    /\ UNCHANGED <<full, asked, refused, left, event, sig, at, where, rung, doubt, came, input,
                   port, tied, rpc, rdoubt, moves, misled>>

Wake(p) ==
    /\ \/ /\ pc[p] = "woken"
          /\ spun' = [spun EXCEPT ![p] = Up(@)]
          /\ UNCHANGED port
       \* One that waits on the port as well takes what is there, the reader's too.
       \/ /\ ~ReaderAlone /\ pc[p] = "asleep" /\ port # {}
          /\ port' = {}
          /\ UNCHANGED spun
    /\ pc' = [pc EXCEPT ![p] = "look"]
    /\ UNCHANGED <<full, asked, refused, left, event, sig, at, where, rung, doubt, came, input,
                   tied, rpc, rdoubt, idle, moves, misled>>

Look(p) ==
    /\ pc[p] \in {"look", "told", "timed"}
    /\ pc' = [pc EXCEPT ![p] = IF full[Link(p)] THEN "ask" ELSE "send"]
    /\ doubt' = [doubt EXCEPT ![p] = IF ~full[Link(p)] THEN 0
                                    ELSE IF pc[p] = "told" THEN 2 ELSE Max(@, 1)]
    /\ Same
    /\ UNCHANGED <<full, asked, refused, left, event, sig, at, where, rung, came, input, port, tied,
                   rpc, rdoubt, moves, misled>>

PutStep(p) == \/ Send(p) \/ Found(p) \/ Ask(p) \/ AskTimed(p)
              \/ Clear(p) \/ Sleep(p) \/ Wake(p) \/ Look(p)

\* A put's time is over: it gives its message up.
Expire(p) ==
    /\ pc[p] \in {"asleep", "timed"}
    /\ left' = [left EXCEPT ![p] = @ - 1]
    /\ pc' = [pc EXCEPT ![p] = "send"]
    /\ doubt' = [doubt EXCEPT ![p] = 0]
    /\ Done
    /\ UNCHANGED <<full, asked, refused, event, sig, at, where, rung, came, input, port, tied, rpc,
                   rdoubt, moves, misled>>

-----------------------------------------------------------------------------
\* The reader.

Owes == left[Reader] > 0
Waits == \E p \in Puts : pc[p] = "asleep"

Top ==
    /\ rpc \in {"top", "told"}
    /\ \/ /\ input
          /\ input' = FALSE
          /\ rpc' = "top" /\ rdoubt' = 0
          /\ Done
          /\ UNCHANGED <<full, asked, refused, left>>
       \/ /\ ~input /\ Owes /\ ~full[Reader]
          /\ left' = [left EXCEPT ![Reader] = @ - 1]
          /\ \E now \in BOOLEAN : full' = [full EXCEPT ![Reader] = now]
          /\ refused' = [refused EXCEPT ![Reader] = FALSE]
          /\ rpc' = "top" /\ rdoubt' = 0
          /\ Done
          /\ UNCHANGED <<asked, input>>
       \* Its write is refused once, and it only looks as it goes round.
       \/ /\ ~input /\ Owes /\ full[Reader]
          /\ rdoubt' = IF rpc = "told" THEN 2 ELSE rdoubt
          /\ refused' = [refused EXCEPT ![Reader] = @ \/ rdoubt' = 0]
          /\ asked' = [asked EXCEPT ![Reader] = @ \/ (rdoubt' = 0 /\ ~ArmAnew)]
          /\ rpc' = IF rdoubt' = 2 THEN "timed" ELSE IF TieFirst THEN "tie" ELSE "arm"
          /\ Same
          /\ UNCHANGED <<full, left, input>>
       \/ /\ ~input /\ ~Owes
          /\ rpc' = "look"
          /\ Same
          /\ UNCHANGED <<full, asked, refused, left, input, rdoubt>>
    /\ UNCHANGED <<event, sig, at, where, rung, pc, doubt, came, port, tied, moves, misled>>

\* A tie that stands is left. One made first clears a set event; one of an event left set, or set by
\* now, is spent at once.
Ties ==
    IF tied THEN Now
    ELSE LET now == IF ReaderClears THEN Clears(Home, {}, Now) ELSE Now IN
         IF now.event[Home] THEN [now EXCEPT !.port = @ \cup {"room"}]
         ELSE [now EXCEPT !.tied = TRUE]

Tie ==
    /\ rpc = "tie"
    /\ UNCHANGED where
    /\ Armed(Reader, Home)
    /\ LET given == Arms(Reader, Home, Ties)
           told == Told(rdoubt, Home, given) IN
       /\ Becomes(given)
       /\ rpc' = IF told THEN "told" ELSE "look"
       /\ Misled(Reader, told)
    /\ Same
    /\ UNCHANGED <<full, refused, left, at, doubt, came, input, rdoubt, moves>>

\* The two the other way round.
ArmThenTie ==
    /\ rpc \in {"arm", "late"}
    /\ UNCHANGED where
    /\ IF rpc = "arm"
       THEN rpc' = "late" /\ Armed(Reader, Home) /\ Becomes(Arms(Reader, Home, Now))
       ELSE rpc' = "look" /\ Becomes(Ties) /\ UNCHANGED <<sig, asked>>
    /\ Same
    /\ UNCHANGED <<full, refused, left, at, doubt, came, input, rdoubt, moves, misled>>

ReaderLook ==
    /\ rpc = "look"
    /\ rpc' = IF input THEN "top"
              ELSE IF ~ReaderAlone /\ Waits THEN "behind"
              ELSE "asleep"
    /\ Same
    /\ UNCHANGED <<full, asked, refused, left, event, sig, at, where, rung, pc, doubt, came, input,
                   port, tied, rdoubt, moves, misled>>

ReaderWakes ==
    /\ \/ rpc = "asleep" /\ port # {} /\ port' = {} /\ idle' = Up(idle) /\ rdoubt' = Max(rdoubt, 1)
       \/ rpc = "timed" /\ port' = {} /\ UNCHANGED <<idle, rdoubt>>
       \/ rpc = "behind" /\ ~Waits /\ UNCHANGED <<port, idle, rdoubt>>
    /\ rpc' = "top"
    /\ UNCHANGED <<full, asked, refused, left, event, sig, at, where, rung, pc, doubt, came, input,
                   tied, spun, moves, misled>>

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

Quiet == idle <= Most /\ \A p \in Puts : spun[p] <= Most

Trusted == ~misled

RoomGoesOn == \A p \in Puts : (pc[p] = "asleep" /\ ~full[Link(p)]) ~> (pc[p] = "send")

InputTaken == input ~> ~input

ReaderSends == \A n \in 1..Owed :
    (left[Reader] = n /\ ~full[Reader]) ~> (left[Reader] < n \/ full[Reader])
=============================================================================
