---------------------------- MODULE WaitingReads ----------------------------
\* Who sleeps on what a session's links bring while the threads that read them wait inside callbacks:
\* each such thread keeps the links it reads, and a call it makes from one waits for the room of that
\* link's peer (crates/wz-capi-coop/src/engine/reply_lacks_room.rs; Session::read_on and read_links_on
\* in engine/direct.rs; OwnerPool::mark_here and shed in engine/owners.rs). The session's seat keeps
\* every link no owner was given. An owner that waits gives the seat every link but that of its call; a
\* waiting thread reads on what it keeps, hands none of it over, and sleeps on what it read to its end.
\*
\* A link whose reader sleeps on others stands still for as long as the call lasts, whatever its peer
\* sends: the lost wake-up of a condition tested in one thread and made true by another. It is ruled out
\* by the order of an event count (Reed and Kanodia, "Synchronization with eventcounts and sequencers",
\* CACM 22(2), 1979): the seat takes note of the count before it asks which links it keeps, the owner
\* moves the count after the links are the seat's, and the seat sleeps only where the count stood. A
\* sleep so named needs no look at the clock.
\*
\* What it keeps:
\*   Watched   the sleep of a thread is named by every link the thread keeps.
\* Each constant that is a part of the protocol can be switched off, and TLC must then find a
\* violation.
\*
\* Taken as given:
\*   A sleep on a link ends once the link holds input, whenever it came (a wait of the stack's that is
\*     level-triggered).
\*   A thread that waits in no call reads every link it keeps.
\*   The seat gives a link in a turn of its own, under the lock an owner gives its links back under.
EXTENDS Naturals

CONSTANTS
    None,           \* no link
    Seat,           \* the thread that reads the links no owner was given
    Owners,         \* the threads links are given to
    Links,          \* the links of the session
    ShedsOthers,    \* an owner that waits gives the seat every link but that of its call
    ShedRings,      \* the seat, where it waits, is told of the links given back to it
    SeatReadsAll,   \* a waiting seat reads every link it keeps
    NamesRead,      \* what a wait read to its end it sleeps on
    OwnAlways       \* a wait reads the link its call came from

VARIABLES
    pc,       \* where each thread is
    from,     \* the link whose record called its program
    left,     \* the links it has yet to read on this round
    named,    \* the links its sleep is named by
    rung,     \* whether it was told to look again since it asked
    keeps,    \* the thread that keeps each link
    input     \* whether each link holds what nobody read

vars == <<pc, from, left, named, rung, keeps, input>>

Threads == {Seat} \cup Owners

Init ==
    /\ pc = [t \in Threads |-> "reads"]
    /\ from = [t \in Threads |-> None]
    /\ left = [t \in Threads |-> {}]
    /\ named = [t \in Threads |-> {}]
    /\ rung = [t \in Threads |-> FALSE]
    /\ keeps = [l \in Links |-> Seat]
    /\ input = [l \in Links |-> FALSE]

Go(t, to) == pc' = [pc EXCEPT ![t] = to]

-----------------------------------------------------------------------------
\* A peer sends.
Comes(l) ==
    /\ ~input[l]
    /\ input' = [input EXCEPT ![l] = TRUE]
    /\ UNCHANGED <<pc, from, left, named, rung, keeps>>

\* The seat, in no call, gives a link to an owner that gave none back in the call it is in.
Gives(l, o) ==
    /\ pc[Seat] = "reads" /\ keeps[l] = Seat /\ pc[o] \in {"reads", "sheds"}
    /\ keeps' = [keeps EXCEPT ![l] = o]
    /\ UNCHANGED <<pc, from, left, named, rung, input>>

\* A thread in no call reads a link it keeps.
Reads(t, l) ==
    /\ pc[t] = "reads" /\ keeps[l] = t /\ input[l]
    /\ input' = [input EXCEPT ![l] = FALSE]
    /\ UNCHANGED <<pc, from, left, named, rung, keeps>>

\* What it read calls the program, whose call finds no room.
Calls(t, l) ==
    /\ pc[t] = "reads" /\ keeps[l] = t
    /\ from' = [from EXCEPT ![t] = l]
    /\ Go(t, IF t = Seat THEN "asks" ELSE "sheds")
    /\ UNCHANGED <<left, named, rung, keeps, input>>

\* An owner that waits gives the seat its other links, and then says so.
Sheds(o) ==
    /\ pc[o] = "sheds"
    /\ keeps' = [l \in Links |->
                    IF ShedsOthers /\ keeps[l] = o /\ l # from[o] THEN Seat ELSE keeps[l]]
    /\ Go(o, "rings")
    /\ UNCHANGED <<from, left, named, rung, input>>

\* An owner in no call gives the seat every link: another session is to be served.
Leaves(o) ==
    /\ pc[o] = "reads" /\ \E l \in Links : keeps[l] = o
    /\ keeps' = [l \in Links |-> IF keeps[l] = o THEN Seat ELSE keeps[l]]
    /\ Go(o, "rings")
    /\ UNCHANGED <<from, left, named, rung, input>>

Rings(o) ==
    /\ pc[o] = "rings"
    /\ pc' = [pc EXCEPT ![o] = IF from[o] = None THEN "reads" ELSE "asks",
                        ![Seat] = IF ShedRings /\ @ = "sleeps" THEN "asks" ELSE @]
    /\ rung' = [rung EXCEPT ![Seat] =
                    IF ShedRings /\ pc[Seat] \in {"asks", "looks"} THEN TRUE ELSE @]
    /\ UNCHANGED <<from, left, named, keeps, input>>

Asks(t) ==
    /\ pc[t] = "asks"
    /\ rung' = [rung EXCEPT ![t] = FALSE]
    /\ left' = [left EXCEPT ![t] =
                    (IF t = Seat /\ SeatReadsAll
                       THEN {l \in Links : keeps[l] = t} \ {from[t]} ELSE {})
                      \cup (IF OwnAlways THEN {from[t]} ELSE {})]
    /\ named' = [named EXCEPT ![t] = {}]
    /\ Go(t, "looks")
    /\ UNCHANGED <<from, keeps, input>>

ReadsOn(t, l) ==
    /\ pc[t] = "looks" /\ l \in left[t]
    /\ input' = [input EXCEPT ![l] = FALSE]
    /\ left' = [left EXCEPT ![t] = @ \ {l}]
    /\ named' = [named EXCEPT ![t] = IF NamesRead THEN @ \cup {l} ELSE @]
    /\ UNCHANGED <<pc, from, rung, keeps>>

\* It sleeps on what it named, and not at all where it was told to look again since it asked.
Sleeps(t) ==
    /\ pc[t] = "looks" /\ left[t] = {}
    /\ Go(t, IF rung[t] THEN "asks" ELSE "sleeps")
    /\ UNCHANGED <<from, left, named, rung, keeps, input>>

\* Input came on a link its sleep is named by.
Wakes(t) ==
    /\ pc[t] = "sleeps" /\ \E l \in named[t] : input[l]
    /\ Go(t, "asks")
    /\ UNCHANGED <<from, left, named, rung, keeps, input>>

\* The peer of its own link made room: the call returns, and the thread reads again.
Room(t) ==
    /\ pc[t] = "sleeps"
    /\ from' = [from EXCEPT ![t] = None]
    /\ named' = [named EXCEPT ![t] = {}]
    /\ rung' = [rung EXCEPT ![t] = FALSE]
    /\ Go(t, "reads")
    /\ UNCHANGED <<left, keeps, input>>

Next ==
    \/ \E l \in Links : Comes(l)
    \/ \E o \in Owners :
         \/ Sheds(o) \/ Leaves(o) \/ Rings(o)
         \/ \E l \in Links : Gives(l, o)
    \/ \E t \in Threads :
         \/ Asks(t) \/ Sleeps(t) \/ Wakes(t) \/ Room(t)
         \/ \E l \in Links : Reads(t, l) \/ Calls(t, l) \/ ReadsOn(t, l)

Spec == Init /\ [][Next]_vars

-----------------------------------------------------------------------------
\* Told of but in the step between an owner's give and its ring, which ends the seat's sleep.
Watched ==
    (\A o \in Owners : pc[o] # "rings") =>
        \A l \in Links : pc[keeps[l]] = "sleeps" => l \in named[keeps[l]]
=============================================================================
