---------------------------- MODULE WaitingReads ----------------------------
\* Who sleeps on what the links bring while the threads that read them wait inside callbacks: each such
\* thread, an owner, holds the link whose record called its program, and the call waits for the room of
\* that link's peer (crates/wz-capi-coop/src/engine/reply_lacks_room.rs; Session::read_on and
\* read_links_on in engine/direct.rs; OwnerPool::mark_here and none_left_to_read in engine/owners.rs).
\* A waiting owner reads on what no other thread is left to read, hands none of it over, and sleeps on
\* what it read to its end.
\*
\* A link nobody reads and nobody sleeps on stands still for as long as the calls last, whatever its
\* peer sends: the lost wake-up of a condition tested in one thread and made true by another, which a
\* flag each raises before it reads the other's rules out (Dijkstra's store before load, "Solution of a
\* problem in concurrent programming control", CACM 8(9), 1965). Here the flag is the mark, and the last
\* owner to raise it answers for every link. A sleep so named needs no look at the clock.
\*
\* What it keeps:
\*   Watched   where every owner sleeps in a call, each link is one some sleep is named by.
\* Each constant that is a part of the protocol can be switched off, and TLC must then find a
\* violation.
\*
\* Taken as given:
\*   A sleep on a link ends once the link holds input, whenever it came (a wait of the stack's that is
\*     level-triggered).
\*   An owner that waits in no call reads every link of an owner that does.
\*   What gives a link lets go of its read before it says so, under the lock the marks are made under.
\*   No owner ends while its links have none other: a pool lets one go that holds no link.
EXTENDS Naturals

CONSTANTS
    None,           \* no owner and no link
    Owners,         \* the threads that read the links
    Links,          \* the links they read, of whatever session
    MarksFirst,     \* an owner says that it waits before it asks whether every owner does
    LastReadsAll,   \* one that finds every owner waiting reads every link
    NamesRead,      \* what it read to its end it sleeps on
    OwnAlways,      \* whatever the others do, it reads the link its call came from
    GiveRings,      \* a link given to the owners has those that wait look again
    First           \* the links they read from the start; the others are given later

VARIABLES
    pc,       \* where each owner is
    from,     \* the link whose record called its program
    marked,   \* whether it said that it waits
    all,      \* whether it found every owner waiting
    left,     \* the links it has yet to read on this round
    named,    \* the links its sleep is named by
    at,       \* the link it reads now beside its own
    rung,     \* whether it was told to look again since it asked
    given,    \* the links the owners were given
    held,     \* who holds each link's read
    input     \* whether each link holds what nobody read

vars == <<pc, from, marked, all, left, named, at, rung, given, held, input>>

Init ==
    /\ pc = [o \in Owners |-> "reads"]
    /\ from = [o \in Owners |-> None]
    /\ marked = [o \in Owners |-> FALSE]
    /\ all = [o \in Owners |-> FALSE]
    /\ left = [o \in Owners |-> {}]
    /\ named = [o \in Owners |-> {}]
    /\ at = [o \in Owners |-> None]
    /\ rung = [o \in Owners |-> FALSE]
    /\ given = First
    /\ held = [l \in Links |-> None]
    /\ input = [l \in Links |-> FALSE]

Go(o, to) == pc' = [pc EXCEPT ![o] = to]

-----------------------------------------------------------------------------
\* A peer sends.
Comes(l) ==
    /\ l \in given /\ ~input[l]
    /\ input' = [input EXCEPT ![l] = TRUE]
    /\ UNCHANGED <<pc, from, marked, all, left, named, at, rung, given, held>>

\* The session gives the owners a link more, a peer it admitted: whoever of them waits looks again.
Gives(l) ==
    /\ l \notin given
    /\ given' = given \cup {l}
    /\ pc' = [o \in Owners |-> IF GiveRings /\ pc[o] = "sleeps" THEN "asks" ELSE pc[o]]
    /\ rung' = [o \in Owners |->
                   IF GiveRings /\ marked[o] /\ pc[o] # "sleeps" THEN TRUE ELSE rung[o]]
    /\ UNCHANGED <<from, marked, all, left, named, at, held, input>>

\* An owner in no call reads a link nobody holds.
Reads(o, l) ==
    /\ pc[o] = "reads" /\ l \in given /\ held[l] = None /\ input[l]
    /\ input' = [input EXCEPT ![l] = FALSE]
    /\ UNCHANGED <<pc, from, marked, all, left, named, at, rung, given, held>>

\* What it read calls the program, whose call finds no room.
Calls(o, l) ==
    /\ pc[o] = "reads" /\ l \in given /\ held[l] = None
    /\ held' = [held EXCEPT ![l] = o]
    /\ from' = [from EXCEPT ![o] = l]
    /\ Go(o, IF MarksFirst THEN "marks" ELSE "asks")
    /\ UNCHANGED <<marked, all, left, named, at, rung, given, input>>

Marks(o) ==
    /\ pc[o] = "marks"
    /\ marked' = [marked EXCEPT ![o] = TRUE]
    /\ Go(o, IF MarksFirst THEN "asks" ELSE "begins")
    /\ UNCHANGED <<from, all, left, named, at, rung, given, held, input>>

Asks(o) ==
    /\ pc[o] = "asks"
    /\ all' = [all EXCEPT ![o] = \A p \in Owners \ {o} : marked[p]]
    /\ rung' = [rung EXCEPT ![o] = FALSE]
    /\ Go(o, IF marked[o] THEN "begins" ELSE "marks")
    /\ UNCHANGED <<from, marked, left, named, at, given, held, input>>

Begins(o) ==
    /\ pc[o] = "begins"
    /\ left' = [left EXCEPT ![o] =
                    (IF all[o] /\ LastReadsAll THEN given \ {from[o]} ELSE {})
                      \cup (IF OwnAlways THEN {from[o]} ELSE {})]
    /\ named' = [named EXCEPT ![o] = {}]
    /\ Go(o, "looks")
    /\ UNCHANGED <<from, marked, all, at, rung, given, held, input>>

Names(o, l) == named' = [named EXCEPT ![o] = IF NamesRead THEN @ \cup {l} ELSE @]

\* The link of its own call it holds already.
ReadsOwn(o) ==
    /\ pc[o] = "looks" /\ from[o] \in left[o]
    /\ input' = [input EXCEPT ![from[o]] = FALSE]
    /\ left' = [left EXCEPT ![o] = @ \ {from[o]}]
    /\ Names(o, from[o])
    /\ UNCHANGED <<pc, from, marked, all, at, rung, given, held>>

\* Any other it takes for the look, and one another owner holds it leaves to that one, by whose sleep
\* it is named: that owner waits too, and holds the link of its own call or reads this one now.
Takes(o, l) ==
    /\ pc[o] = "looks" /\ l \in left[o] /\ l # from[o]
    /\ left' = [left EXCEPT ![o] = @ \ {l}]
    /\ IF held[l] = None
         THEN /\ held' = [held EXCEPT ![l] = o]
              /\ at' = [at EXCEPT ![o] = l]
              /\ Go(o, "reads on")
         ELSE UNCHANGED <<pc, at, held>>
    /\ UNCHANGED <<from, marked, all, named, rung, given, input>>

ReadsOn(o) ==
    /\ pc[o] = "reads on"
    /\ input' = [input EXCEPT ![at[o]] = FALSE]
    /\ held' = [held EXCEPT ![at[o]] = None]
    /\ Names(o, at[o])
    /\ at' = [at EXCEPT ![o] = None]
    /\ Go(o, "looks")
    /\ UNCHANGED <<from, marked, all, left, rung, given>>

\* It sleeps on what it named, and not at all where it was told to look again since it asked.
Sleeps(o) ==
    /\ pc[o] = "looks" /\ left[o] = {}
    /\ Go(o, IF rung[o] THEN "asks" ELSE "sleeps")
    /\ UNCHANGED <<from, marked, all, left, named, at, rung, given, held, input>>

\* Input came on a link its sleep is named by.
Wakes(o) ==
    /\ pc[o] = "sleeps" /\ \E l \in named[o] : input[l]
    /\ Go(o, "asks")
    /\ UNCHANGED <<from, marked, all, left, named, at, rung, given, held, input>>

\* The peer of its own link made room: the call returns, and the owner reads again.
Room(o) ==
    /\ pc[o] = "sleeps"
    /\ held' = [held EXCEPT ![from[o]] = None]
    /\ from' = [from EXCEPT ![o] = None]
    /\ marked' = [marked EXCEPT ![o] = FALSE]
    /\ all' = [all EXCEPT ![o] = FALSE]
    /\ named' = [named EXCEPT ![o] = {}]
    /\ rung' = [rung EXCEPT ![o] = FALSE]
    /\ Go(o, "reads")
    /\ UNCHANGED <<left, at, given, input>>

Next ==
    \/ \E l \in Links : Comes(l) \/ Gives(l)
    \/ \E o \in Owners :
         \/ Marks(o) \/ Asks(o) \/ Begins(o) \/ ReadsOwn(o) \/ ReadsOn(o)
         \/ Sleeps(o) \/ Wakes(o) \/ Room(o)
         \/ \E l \in Links : Reads(o, l) \/ Calls(o, l) \/ Takes(o, l)

Spec == Init /\ [][Next]_vars

-----------------------------------------------------------------------------
Watched ==
    (\A o \in Owners : pc[o] = "sleeps") => (\A l \in given : \E o \in Owners : l \in named[o])
=============================================================================
