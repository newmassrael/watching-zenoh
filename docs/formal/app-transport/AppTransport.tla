---- MODULE AppTransport ----
(***************************************************************************)
(* How a session keeps the promise of AppTransportService (SCE ADR 0115,   *)
(* D2): the table of a transport's links                                   *)
(* (crates/wz-session-core/src/app_link_table.rs), the machine of each     *)
(* link (sources/session/app_link.scxml), the host that takes what is due  *)
(* from the table and calls the program outside the table's lock, the      *)
(* session's writers and reader, and the program as environment.           *)
(*                                                                         *)
(* A send is three steps: the table lets a writer through (begin_send,     *)
(* whose ticket records whether a writable came since), the program's send *)
(* runs and returns, and the table hears the answer (send_answered). The   *)
(* program's events may come between any two of them; a would-block heard  *)
(* after a writable the send did not see is retried at once.               *)
(*                                                                         *)
(* The host takes one due item at a time (next_due: every close, then      *)
(* every drained), calls the program, and reports a close's return         *)
(* (close_done). A row is freed, and its handle unknown, once its link is  *)
(* let go, closed, and owes nothing.                                       *)
(*                                                                         *)
(* Parts, each a constant a configuration sets FALSE and must fail without *)
(* (README.md says what each keeps and what fails):                       *)
(*   SeeWritables, ResumeAtOffset, OneCallPerLink, RefuseTakesNothing,     *)
(*   DrainedAtHalf, NoCloseOnGone, FreeWhenNoCallOut, ReleaseOwesNoDrained. *)
(* WritableMark says how a ticket sees a writable: "flag", set by each     *)
(* writable and cleared when a send begins, or "counter", a count of       *)
(* writables kept modulo WrapAt and compared with the ticket's copy.       *)
(*                                                                         *)
(* Taken as given: the program takes a prefix of what it is offered; a     *)
(* program that answered would-block reports writable once it takes bytes  *)
(* again; a program that answered an open pending reports it up or gone.   *)
(***************************************************************************)
EXTENDS Naturals, FiniteSets

CONSTANTS
    Links, Datagram, MaxOut, MaxIn, Queue,
    \* the session's writers: tasks that each send on one link at a time
    Writers,
    \* the most would-blocks the program answers on a link, so that it takes bytes in the end
    MaxBlocks,
    \* the most writables the program reports on a link that it did not owe
    MaxSpurious,
    \* how a ticket sees a writable, and the modulus of the counter
    WritableMark, WrapAt,
    \* a value that names no link (a model value)
    NoLink,
    \* the parts
    SeeWritables, ResumeAtOffset, OneCallPerLink, RefuseTakesNothing, DrainedAtHalf,
    NoCloseOnGone, FreeWhenNoCallOut, ReleaseOwesNoDrained

Parts == {SeeWritables, ResumeAtOffset, OneCallPerLink, RefuseTakesNothing, DrainedAtHalf,
          NoCloseOnGone, FreeWhenNoCallOut, ReleaseOwesNoDrained}

ASSUME /\ Datagram \subseteq Links /\ MaxOut \in Nat /\ MaxIn \in Nat /\ Queue \in Nat \ {0}
       /\ MaxBlocks \in Nat /\ MaxSpurious \in Nat /\ WrapAt \in Nat \ {0}
       /\ WritableMark \in {"flag", "counter"} /\ NoLink \notin Links
       /\ \A b \in Parts : b \in BOOLEAN

Machine == {"None", "Opening", "Open", "Blocked", "Closing", "Closed"}
Answers == {"took", "block", "closed", "failed"}

VARIABLES
    \* the table: each link's machine, whether the session let it go, whether its row is free,
    \* its close and its drained owed to the program, its send flag, and how it sees writables
    m, released, freed, closeDue, drainDue, sending, writables, sinceBegin,
    \* the program's calls out on each link: how many, and which; and how many the table counts
    \* out, from the call it let through to the answer it heard
    calls, openOut, closeOut, drainOut, tcalls,
    \* the session's open was called; how many closes it called
    openCalled, closeCalls,
    \* the program's open answered and not yet heard by the table
    openAns,
    \* the host: the item it took from the table and has not finished, and its link
    hostPh, hostL,
    \* the session's bytes: written, the offset its writers send from, the last byte the last
    \* send let through offered
    wanted, off, offEnd,
    \* each writer's send: its phase, link, what its ticket saw, how many it offered, the
    \* program's answer and how many it took
    tk,
    \* the program: bytes taken, would-blocks answered, a writable owed, writables reported
    \* not owed, an open answered pending and not resolved
    taken, blocks, owesWritable, spurious, pendingOpen,
    \* ghosts the promise reads: the last send answered would-block, a writable came since the
    \* last send began, a send answered closed or failed (or a datagram taken in part)
    blockedAns, writableSince, fatal,
    \* incoming: bytes the table took, read, a refusal for full not yet read down, the program
    \* waiting to be told drained, and the bytes the program handed that were taken
    handed, read, refusedFull, waitsDrained, given

tableV == <<m, released, freed, closeDue, drainDue, sending, writables, sinceBegin>>
callV == <<calls, openOut, closeOut, drainOut, tcalls, openCalled, closeCalls, openAns>>
hostV == <<hostPh, hostL>>
sessV == <<wanted, off, offEnd, tk>>
progV == <<taken, blocks, owesWritable, spurious, pendingOpen>>
ghostV == <<blockedAns, writableSince, fatal>>
inV == <<handed, read, refusedFull, waitsDrained, given>>
vars == <<tableV, callV, hostV, sessV, progV, ghostV, inV>>

Ticket == [ph : {"idle", "out", "back"}, l : Links \cup {NoLink}, seen : 0..(WrapAt - 1),
           n : 0..MaxOut, ans : Answers \cup {"none"}, k : 0..MaxOut]
IdleTicket == [ph |-> "idle", l |-> NoLink, seen |-> 0, n |-> 0, ans |-> "none", k |-> 0]

TypeOK ==
    /\ m \in [Links -> Machine]
    /\ released \in [Links -> BOOLEAN] /\ freed \in [Links -> BOOLEAN]
    /\ closeDue \in [Links -> BOOLEAN] /\ drainDue \in [Links -> BOOLEAN]
    /\ sending \in [Links -> BOOLEAN] /\ writables \in [Links -> 0..(WrapAt - 1)]
    /\ sinceBegin \in [Links -> BOOLEAN]
    /\ calls \in [Links -> Nat]
    /\ openOut \in [Links -> BOOLEAN] /\ closeOut \in [Links -> BOOLEAN]
    /\ drainOut \in [Links -> BOOLEAN] /\ tcalls \in [Links -> Nat]
    /\ openCalled \in [Links -> BOOLEAN] /\ closeCalls \in [Links -> Nat]
    /\ openAns \in [Links -> {"none", "up", "pending", "refused"}]
    /\ hostPh \in {"idle", "close", "drained"} /\ hostL \in Links \cup {NoLink}
    /\ wanted \in [Links -> 0..MaxOut] /\ off \in [Links -> 0..MaxOut]
    /\ offEnd \in [Links -> 0..MaxOut]
    /\ tk \in [Writers -> Ticket]
    /\ taken \in [Links -> Nat] /\ blocks \in [Links -> 0..MaxBlocks]
    /\ owesWritable \in [Links -> BOOLEAN] /\ spurious \in [Links -> 0..MaxSpurious]
    /\ pendingOpen \in [Links -> BOOLEAN]
    /\ blockedAns \in [Links -> BOOLEAN] /\ writableSince \in [Links -> BOOLEAN]
    /\ fatal \in [Links -> BOOLEAN]
    /\ handed \in [Links -> Nat] /\ read \in [Links -> Nat]
    /\ refusedFull \in [Links -> BOOLEAN] /\ waitsDrained \in [Links -> BOOLEAN]
    /\ given \in [Links -> 0..MaxIn]

Init ==
    /\ m = [l \in Links |-> "None"]
    /\ released = [l \in Links |-> FALSE] /\ freed = [l \in Links |-> FALSE]
    /\ closeDue = [l \in Links |-> FALSE] /\ drainDue = [l \in Links |-> FALSE]
    /\ sending = [l \in Links |-> FALSE] /\ writables = [l \in Links |-> 0]
    /\ sinceBegin = [l \in Links |-> FALSE]
    /\ calls = [l \in Links |-> 0]
    /\ openOut = [l \in Links |-> FALSE] /\ closeOut = [l \in Links |-> FALSE]
    /\ drainOut = [l \in Links |-> FALSE] /\ tcalls = [l \in Links |-> 0]
    /\ openCalled = [l \in Links |-> FALSE] /\ closeCalls = [l \in Links |-> 0]
    /\ openAns = [l \in Links |-> "none"]
    /\ hostPh = "idle" /\ hostL = NoLink
    /\ wanted = [l \in Links |-> 0] /\ off = [l \in Links |-> 0]
    /\ offEnd = [l \in Links |-> 0]
    /\ tk = [w \in Writers |-> IdleTicket]
    /\ taken = [l \in Links |-> 0] /\ blocks = [l \in Links |-> 0]
    /\ owesWritable = [l \in Links |-> FALSE] /\ spurious = [l \in Links |-> 0]
    /\ pendingOpen = [l \in Links |-> FALSE]
    /\ blockedAns = [l \in Links |-> FALSE] /\ writableSince = [l \in Links |-> FALSE]
    /\ fatal = [l \in Links |-> FALSE]
    /\ handed = [l \in Links |-> 0] /\ read = [l \in Links |-> 0]
    /\ refusedFull = [l \in Links |-> FALSE] /\ waitsDrained = [l \in Links |-> FALSE]
    /\ given = [l \in Links |-> 0]

\* The table holds the link: the program's calls on it are answered by its state, not unknown.
Held(l) == m[l] # "None" /\ ~freed[l]

\* is_done: the link is let go, closed, and its row owes nothing; with FreeWhenNoCallOut, nothing
\* includes a call of the program's the table let through on the link (an open, a send, a close
\* or a drained the host took) and has not heard the end of (tc).
Done(l, mv, rel, cd, dd, hp, hl, tc) ==
    /\ rel /\ mv = "Closed" /\ ~cd /\ ~dd
    /\ FreeWhenNoCallOut => tc = 0

\* The table lets a call of the program's through on a link: with OneCallPerLink, only when it
\* counts none out there; without, the send flag alone keeps two sends apart.
MayCall(l) == IF OneCallPerLink THEN tcalls[l] = 0 ELSE TRUE

\* A writable the send's ticket did not see.
SawNewWritable(l, t) ==
    IF WritableMark = "flag" THEN sinceBegin[l] ELSE writables[l] # t.seen

(***************************************************************************)
(* The session                                                             *)
(***************************************************************************)
Reserve(l) ==
    /\ m[l] = "None"
    /\ m' = [m EXCEPT ![l] = "Opening"]
    /\ UNCHANGED <<released, freed, closeDue, drainDue, sending, writables, sinceBegin>>
    /\ UNCHANGED <<callV, hostV, sessV, progV, ghostV, inV>>

Write(l) ==
    /\ Held(l) /\ ~released[l] /\ wanted[l] < MaxOut
    /\ wanted' = [wanted EXCEPT ![l] = @ + 1]
    /\ UNCHANGED <<off, offEnd, tk>>
    /\ UNCHANGED <<tableV, callV, hostV, progV, ghostV, inV>>

OpenCall(l) ==
    /\ m[l] = "Opening" /\ ~released[l] /\ ~openCalled[l] /\ MayCall(l)
    /\ calls' = [calls EXCEPT ![l] = @ + 1]
    /\ tcalls' = [tcalls EXCEPT ![l] = @ + 1]
    /\ openOut' = [openOut EXCEPT ![l] = TRUE]
    /\ openCalled' = [openCalled EXCEPT ![l] = TRUE]
    /\ UNCHANGED <<closeOut, drainOut, closeCalls, openAns>>
    /\ UNCHANGED <<tableV, hostV, sessV, progV, ghostV, inV>>

\* The table hears what the program's open answered; a report the program made first stands.
OpenHeard(l) ==
    /\ openAns[l] # "none"
    /\ openAns' = [openAns EXCEPT ![l] = "none"]
    /\ tcalls' = [tcalls EXCEPT ![l] = @ - 1]
    /\ LET mv == IF m[l] # "Opening" THEN m[l]
                 ELSE CASE openAns[l] = "up" -> "Open"
                        [] openAns[l] = "refused" -> "Closed"
                        [] OTHER -> m[l]
       IN /\ m' = [m EXCEPT ![l] = mv]
          /\ freed' = [freed EXCEPT ![l] = @ \/ (FreeWhenNoCallOut /\
                         Done(l, mv, released[l], closeDue[l], drainDue[l], hostPh, hostL,
                              tcalls[l] - 1))]
    /\ UNCHANGED <<released, closeDue, drainDue, sending, writables, sinceBegin>>
    /\ UNCHANGED <<calls, openOut, closeOut, drainOut, openCalled, closeCalls>>
    /\ UNCHANGED <<hostV, sessV, progV, ghostV, inV>>

BeginSend(w, l) ==
    /\ tk[w].ph = "idle"
    /\ Held(l) /\ m[l] = "Open" /\ off[l] < wanted[l]
    /\ ~sending[l] /\ MayCall(l)
    /\ sending' = [sending EXCEPT ![l] = TRUE]
    /\ sinceBegin' = [sinceBegin EXCEPT ![l] = FALSE]
    /\ \E n \in 1..(wanted[l] - off[l]) :
          /\ tk' = [tk EXCEPT ![w] = [ph |-> "out", l |-> l, seen |-> writables[l], n |-> n,
                                       ans |-> "none", k |-> 0]]
          /\ offEnd' = [offEnd EXCEPT ![l] = off[l] + n]
    /\ calls' = [calls EXCEPT ![l] = @ + 1]
    /\ tcalls' = [tcalls EXCEPT ![l] = @ + 1]
    /\ writableSince' = [writableSince EXCEPT ![l] = FALSE]
    /\ blockedAns' = [blockedAns EXCEPT ![l] = FALSE]
    /\ UNCHANGED <<m, released, freed, closeDue, drainDue, writables>>
    /\ UNCHANGED <<openOut, closeOut, drainOut, openCalled, closeCalls, openAns>>
    /\ UNCHANGED <<wanted, off, fatal>>
    /\ UNCHANGED <<hostV, progV, inV>>

\* send_answered: the table hears what the program's send answered.
SendAnswered(w) ==
    /\ tk[w].ph = "back"
    /\ LET t == tk[w]
           l == t.l
           live == ~freed[l] /\ m[l] \notin {"Closing", "Closed"}
           newM == CASE ~live -> m
                     [] t.ans = "took" /\ l \in Datagram /\ t.k < t.n /\ m[l] = "Open" ->
                            [m EXCEPT ![l] = "Closed"]
                     [] t.ans = "block" /\ ~(SeeWritables /\ SawNewWritable(l, t))
                            /\ m[l] = "Open" -> [m EXCEPT ![l] = "Blocked"]
                     [] t.ans \in {"closed", "failed"} /\ m[l] = "Open" ->
                            [m EXCEPT ![l] = "Closed"]
                     [] OTHER -> m
       IN /\ tk' = [tk EXCEPT ![w] = IdleTicket]
          /\ sending' = IF freed[l] THEN sending ELSE [sending EXCEPT ![l] = FALSE]
          /\ off' = IF live /\ t.ans = "took"
                    THEN [off EXCEPT ![l] = @ + (IF ResumeAtOffset THEN t.k ELSE 0)]
                    ELSE off
          /\ m' = newM
          /\ tcalls' = [tcalls EXCEPT ![l] = @ - 1]
          /\ freed' = [freed EXCEPT ![l] = @ \/ (FreeWhenNoCallOut /\
                         Done(l, newM[l], released[l], closeDue[l], drainDue[l], hostPh, hostL,
                              tcalls[l] - 1))]
    /\ UNCHANGED <<released, closeDue, drainDue, writables, sinceBegin>>
    /\ UNCHANGED <<calls, openOut, closeOut, drainOut, openCalled, closeCalls, openAns>>
    /\ UNCHANGED <<hostV, wanted, offEnd, progV, ghostV, inV>>

\* The session reads one byte the table took. A link read down to half of its bound after it
\* refused the program for being full owes the program drained.
SessionRead(l) ==
    /\ Held(l) /\ ~released[l] /\ read[l] < handed[l]
    /\ read' = [read EXCEPT ![l] = @ + 1]
    /\ IF DrainedAtHalf /\ refusedFull[l] /\ 2 * (handed[l] - (read[l] + 1)) <= Queue
       THEN /\ refusedFull' = [refusedFull EXCEPT ![l] = FALSE]
            /\ drainDue' = [drainDue EXCEPT ![l] = TRUE]
       ELSE UNCHANGED <<refusedFull, drainDue>>
    /\ UNCHANGED <<m, released, freed, closeDue, sending, writables, sinceBegin>>
    /\ UNCHANGED <<handed, waitsDrained, given>>
    /\ UNCHANGED <<callV, hostV, sessV, progV, ghostV>>

\* The session lets the link go: the machine's session.close; a closed link is freed when it owes
\* nothing.
Release(l) ==
    /\ m[l] # "None" /\ ~released[l] /\ ~freed[l]
    /\ released' = [released EXCEPT ![l] = TRUE]
    /\ LET wasClosed == m[l] = "Closed"
           mv == IF m[l] \in {"Opening", "Open", "Blocked"} THEN "Closing" ELSE m[l]
           cd == IF wasClosed THEN (closeDue[l] \/ ~NoCloseOnGone) ELSE TRUE
           dd == IF ReleaseOwesNoDrained THEN FALSE ELSE drainDue[l]
       IN /\ m' = [m EXCEPT ![l] = mv]
          /\ closeDue' = [closeDue EXCEPT ![l] = cd]
          /\ drainDue' = [drainDue EXCEPT ![l] = dd]
          /\ refusedFull' = IF ReleaseOwesNoDrained THEN [refusedFull EXCEPT ![l] = FALSE]
                            ELSE refusedFull
          /\ freed' = [freed EXCEPT ![l] = Done(l, mv, TRUE, cd, dd, hostPh, hostL, tcalls[l])]
    /\ UNCHANGED <<sending, writables, sinceBegin>>
    /\ UNCHANGED <<handed, read, waitsDrained, given>>
    /\ UNCHANGED <<callV, hostV, sessV, progV, ghostV>>

(***************************************************************************)
(* The host                                                                *)
(***************************************************************************)
\* next_due hands out a close first: the host takes it, and the row may be freed then.
\* With OneCallPerLink next_due passes over a link with a call out: its item stays due. The item
\* it hands out is a call let through, counted out until its end is reported.
HostTakeClose(l) ==
    /\ hostPh = "idle" /\ closeDue[l] /\ MayCall(l)
    /\ hostPh' = "close" /\ hostL' = l
    /\ closeDue' = [closeDue EXCEPT ![l] = FALSE]
    /\ tcalls' = [tcalls EXCEPT ![l] = @ + 1]
    /\ freed' = [freed EXCEPT ![l] = @ \/ Done(l, m[l], released[l], FALSE, drainDue[l],
                                                 "close", l, tcalls[l] + 1)]
    /\ UNCHANGED <<m, released, drainDue, sending, writables, sinceBegin>>
    /\ UNCHANGED <<calls, openOut, closeOut, drainOut, openCalled, closeCalls, openAns>>
    /\ UNCHANGED <<sessV, progV, ghostV, inV>>

\* ... then a drained, once no close is due anywhere.
HostTakeDrained(l) ==
    /\ hostPh = "idle" /\ drainDue[l] /\ MayCall(l)
    /\ \A j \in Links : ~(closeDue[j] /\ MayCall(j))
    /\ hostPh' = "drained" /\ hostL' = l
    /\ drainDue' = [drainDue EXCEPT ![l] = FALSE]
    /\ tcalls' = [tcalls EXCEPT ![l] = @ + 1]
    /\ freed' = [freed EXCEPT ![l] = @ \/ Done(l, m[l], released[l], closeDue[l], FALSE,
                                                 "drained", l, tcalls[l] + 1)]
    /\ UNCHANGED <<m, released, closeDue, sending, writables, sinceBegin>>
    /\ UNCHANGED <<calls, openOut, closeOut, drainOut, openCalled, closeCalls, openAns>>
    /\ UNCHANGED <<sessV, progV, ghostV, inV>>

\* The host calls the program for the item it took.
HostCall ==
    /\ hostPh # "idle"
    /\ calls' = [calls EXCEPT ![hostL] = @ + 1]
    /\ IF hostPh = "close"
       THEN /\ closeOut' = [closeOut EXCEPT ![hostL] = TRUE]
            /\ closeCalls' = [closeCalls EXCEPT ![hostL] = @ + 1]
            /\ UNCHANGED drainOut
       ELSE /\ drainOut' = [drainOut EXCEPT ![hostL] = TRUE]
            /\ UNCHANGED <<closeOut, closeCalls>>
    /\ hostPh' = "idle" /\ hostL' = NoLink
    /\ UNCHANGED <<openOut, tcalls, openCalled, openAns>>
    /\ UNCHANGED <<tableV, sessV, progV, ghostV, inV>>

(***************************************************************************)
(* The program                                                             *)
(***************************************************************************)
ProgramOpenReturns(l) ==
    /\ openOut[l]
    /\ openOut' = [openOut EXCEPT ![l] = FALSE]
    /\ calls' = [calls EXCEPT ![l] = @ - 1]
    /\ \E a \in {"up", "pending", "refused"} :
          /\ openAns' = [openAns EXCEPT ![l] = a]
          /\ pendingOpen' = [pendingOpen EXCEPT ![l] = (a = "pending")]
    /\ UNCHANGED <<closeOut, drainOut, tcalls, openCalled, closeCalls>>
    /\ UNCHANGED <<taken, blocks, owesWritable, spurious>>
    /\ UNCHANGED <<tableV, hostV, sessV, ghostV, inV>>

\* The program's send returns: it took k of the offered bytes, from the first, or answered
\* would-block, closed or failed.
ProgramSendReturns(w) ==
    /\ tk[w].ph = "out"
    /\ LET t == tk[w]
           l == t.l
       IN /\ calls' = [calls EXCEPT ![l] = @ - 1]
          /\ \/ \E k \in 1..t.n :
                   /\ tk' = [tk EXCEPT ![w] = [t EXCEPT !.ph = "back", !.ans = "took", !.k = k]]
                   /\ taken' = [taken EXCEPT ![l] = @ + k]
                   /\ fatal' = IF l \in Datagram /\ k < t.n THEN [fatal EXCEPT ![l] = TRUE]
                               ELSE fatal
                   /\ UNCHANGED <<blocks, owesWritable, blockedAns>>
             \/ /\ blocks[l] < MaxBlocks
                /\ tk' = [tk EXCEPT ![w] = [t EXCEPT !.ph = "back", !.ans = "block"]]
                /\ blocks' = [blocks EXCEPT ![l] = @ + 1]
                /\ owesWritable' = [owesWritable EXCEPT ![l] = TRUE]
                /\ blockedAns' = [blockedAns EXCEPT ![l] = TRUE]
                /\ UNCHANGED <<taken, fatal>>
             \/ \E a \in {"closed", "failed"} :
                   /\ tk' = [tk EXCEPT ![w] = [t EXCEPT !.ph = "back", !.ans = a]]
                   /\ fatal' = [fatal EXCEPT ![l] = TRUE]
                   /\ UNCHANGED <<taken, blocks, owesWritable, blockedAns>>
    /\ UNCHANGED <<openOut, closeOut, drainOut, tcalls, openCalled, closeCalls, openAns>>
    /\ UNCHANGED <<spurious, pendingOpen, writableSince>>
    /\ UNCHANGED <<tableV, hostV, wanted, off, offEnd, inV>>

\* The program's close returns, and the host reports it (close_done).
ProgramCloseReturns(l) ==
    /\ closeOut[l]
    /\ closeOut' = [closeOut EXCEPT ![l] = FALSE]
    /\ calls' = [calls EXCEPT ![l] = @ - 1]
    /\ tcalls' = [tcalls EXCEPT ![l] = @ - 1]
    /\ LET mv == IF m[l] = "Closing" THEN "Closed" ELSE m[l]
       IN /\ m' = [m EXCEPT ![l] = mv]
          /\ closeDue' = [closeDue EXCEPT ![l] = FALSE]
          /\ freed' = [freed EXCEPT ![l] = @ \/ Done(l, mv, released[l], FALSE, drainDue[l],
                                                       hostPh, hostL, tcalls[l] - 1)]
    /\ waitsDrained' = [waitsDrained EXCEPT ![l] = FALSE]
    /\ UNCHANGED <<released, drainDue, sending, writables, sinceBegin>>
    /\ UNCHANGED <<openOut, drainOut, openCalled, closeCalls, openAns>>
    /\ UNCHANGED <<handed, read, refusedFull, given>>
    /\ UNCHANGED <<hostV, sessV, progV, ghostV>>

\* The program's drained returns, and the host reports it.
ProgramDrainedReturns(l) ==
    /\ drainOut[l]
    /\ drainOut' = [drainOut EXCEPT ![l] = FALSE]
    /\ calls' = [calls EXCEPT ![l] = @ - 1]
    /\ tcalls' = [tcalls EXCEPT ![l] = @ - 1]
    /\ freed' = [freed EXCEPT ![l] = @ \/ (FreeWhenNoCallOut /\
                   Done(l, m[l], released[l], closeDue[l], drainDue[l], hostPh, hostL,
                        tcalls[l] - 1))]
    /\ waitsDrained' = [waitsDrained EXCEPT ![l] = FALSE]
    /\ UNCHANGED <<openOut, closeOut, openCalled, closeCalls, openAns>>
    /\ UNCHANGED <<handed, read, refusedFull, given>>
    /\ UNCHANGED <<m, released, closeDue, drainDue, sending, writables, sinceBegin>>
    /\ UNCHANGED <<hostV, sessV, progV, ghostV>>

\* The program says the link it was asked to open is up.
Connected(l) ==
    /\ Held(l) /\ m[l] = "Opening" /\ openCalled[l]
    /\ m' = [m EXCEPT ![l] = "Open"]
    /\ pendingOpen' = [pendingOpen EXCEPT ![l] = FALSE]
    /\ UNCHANGED <<released, freed, closeDue, drainDue, sending, writables, sinceBegin>>
    /\ UNCHANGED <<taken, blocks, owesWritable, spurious>>
    /\ UNCHANGED <<callV, hostV, sessV, ghostV, inV>>

\* The program says the link is gone (or its open failed).
ProgramClosed(l) ==
    /\ Held(l) /\ m[l] # "Closed" /\ openCalled[l]
    /\ m' = [m EXCEPT ![l] = "Closed"]
    /\ pendingOpen' = [pendingOpen EXCEPT ![l] = FALSE]
    /\ freed' = [freed EXCEPT ![l] = Done(l, "Closed", released[l], closeDue[l], drainDue[l],
                                         hostPh, hostL, tcalls[l])]
    /\ UNCHANGED <<released, closeDue, drainDue, sending, writables, sinceBegin>>
    /\ UNCHANGED <<taken, blocks, owesWritable, spurious>>
    /\ UNCHANGED <<callV, hostV, sessV, ghostV, inV>>

\* The program says the link takes bytes again: the writable it owes after a would-block, or one
\* it did not owe.
Writable(l) ==
    /\ Held(l) /\ m[l] # "Closed"
    /\ owesWritable[l] \/ spurious[l] < MaxSpurious
    /\ owesWritable' = [owesWritable EXCEPT ![l] = FALSE]
    /\ spurious' = IF owesWritable[l] THEN spurious ELSE [spurious EXCEPT ![l] = @ + 1]
    /\ writables' = [writables EXCEPT ![l] = (@ + 1) % WrapAt]
    /\ sinceBegin' = [sinceBegin EXCEPT ![l] = TRUE]
    /\ writableSince' = [writableSince EXCEPT ![l] = TRUE]
    /\ m' = IF m[l] = "Blocked" THEN [m EXCEPT ![l] = "Open"] ELSE m
    /\ UNCHANGED <<released, freed, closeDue, drainDue, sending>>
    /\ UNCHANGED <<taken, blocks, pendingOpen, blockedAns, fatal>>
    /\ UNCHANGED <<callV, hostV, sessV, inV>>

\* The program hands in its next k bytes. A run refused as full the program hands in again once
\* told drained.
Hand(l) ==
    /\ Held(l) /\ openCalled[l] /\ ~waitsDrained[l] /\ given[l] < MaxIn
    /\ \E k \in 1..(MaxIn - given[l]) :
          IF m[l] \in {"Open", "Blocked"} /\ k <= Queue
          THEN IF handed[l] # read[l] /\ handed[l] - read[l] + k > Queue
               THEN /\ refusedFull' = [refusedFull EXCEPT ![l] = TRUE]
                    /\ waitsDrained' = [waitsDrained EXCEPT ![l] = TRUE]
                    /\ handed' = IF RefuseTakesNothing THEN handed
                                 ELSE [handed EXCEPT ![l] = read[l] + Queue]
                    /\ UNCHANGED given
               ELSE /\ handed' = [handed EXCEPT ![l] = @ + k]
                    /\ given' = [given EXCEPT ![l] = @ + k]
                    /\ UNCHANGED <<refusedFull, waitsDrained>>
          ELSE UNCHANGED <<handed, given, refusedFull, waitsDrained>>
    /\ UNCHANGED read
    /\ UNCHANGED <<tableV, callV, hostV, sessV, progV, ghostV>>

Next ==
    \/ \E l \in Links :
          \/ Reserve(l) \/ Write(l) \/ OpenCall(l) \/ OpenHeard(l) \/ SessionRead(l)
          \/ Release(l) \/ HostTakeClose(l) \/ HostTakeDrained(l)
          \/ ProgramOpenReturns(l) \/ ProgramCloseReturns(l) \/ ProgramDrainedReturns(l)
          \/ Connected(l) \/ ProgramClosed(l) \/ Writable(l) \/ Hand(l)
          \/ \E w \in Writers : BeginSend(w, l)
    \/ HostCall
    \/ \E w \in Writers : SendAnswered(w) \/ ProgramSendReturns(w)

Spec == Init /\ [][Next]_vars

(***************************************************************************)
(* Progress, under the fairness of the session, the host and the program  *)
(***************************************************************************)
Fairness ==
    /\ \A l \in Links :
          /\ WF_vars(OpenCall(l)) /\ WF_vars(OpenHeard(l)) /\ WF_vars(SessionRead(l))
          /\ WF_vars(HostTakeClose(l)) /\ WF_vars(HostTakeDrained(l))
          /\ WF_vars(ProgramOpenReturns(l)) /\ WF_vars(ProgramCloseReturns(l))
          /\ WF_vars(ProgramDrainedReturns(l))
          /\ WF_vars(owesWritable[l] /\ Writable(l))
          /\ WF_vars(pendingOpen[l] /\ (Connected(l) \/ ProgramClosed(l)))
          /\ WF_vars(waitsDrained[l] = FALSE /\ Hand(l))
          /\ \A w \in Writers : WF_vars(BeginSend(w, l))
    /\ WF_vars(HostCall)
    /\ \A w \in Writers : WF_vars(SendAnswered(w)) /\ WF_vars(ProgramSendReturns(w))

LiveSpec == Spec /\ Fairness

\* A blocked link is not left blocked.
Unblocks == \A l \in Links : (m[l] = "Blocked") ~> (m[l] # "Blocked")
\* A program refused for being full is told drained, or its link is let go.
DrainedTold == \A l \in Links : waitsDrained[l] ~> (~waitsDrained[l] \/ released[l])
\* A link let go is in the end forgotten: its row is free and its handle unknown.
Forgotten == \A l \in Links : released[l] ~> freed[l]

(***************************************************************************)
(* Invariants                                                              *)
(***************************************************************************)
\* On a link that may still send, the writers send from the byte after the last one the program
\* took.
OffsetIsTaken ==
    \A l \in Links : (m[l] \in {"Open", "Blocked"} /\ ~fatal[l]
                      /\ \A w \in Writers : tk[w].l # l \/ tk[w].ph = "idle") =>
                        off[l] = taken[l]
\* The table took exactly the bytes the program handed and was answered taken.
HandedIsGiven == \A l \in Links : handed[l] = given[l]
\* At most one call of the program's is out on a link.
OneCall == \A l \in Links : calls[l] <= 1
\* A blocked link waits for a writable the program owes.
BlockedOwed == \A l \in Links : m[l] = "Blocked" => owesWritable[l]
\* The program's close is called at most once on a link.
CloseOnce == \A l \in Links : closeCalls[l] <= 1
\* No call of the session's is out on a link whose handle is unknown.
NothingOnFreed == \A l \in Links : freed[l] => calls[l] = 0 /\ ~(hostPh # "idle" /\ hostL = l)

(***************************************************************************)
(* The promise                                                             *)
(***************************************************************************)
CallOf(l) ==
    CASE closeOut[l] -> "close"
      [] drainOut[l] -> "drained"
      [] openOut[l] -> "open"
      [] \E w \in Writers : tk[w].ph = "out" /\ tk[w].l = l -> "send"
      [] OTHER -> "none"

StOf(l) ==
    CASE m[l] = "None" -> "none"
      [] freed[l] -> "released"
      [] m[l] = "Opening" -> "opening"
      [] m[l] \in {"Open", "Blocked"} -> "up"
      [] m[l] = "Closing" -> "closing"
      [] closeDue[l] \/ closeOut[l] \/ (hostPh = "close" /\ hostL = l) -> "closing"
      [] closeCalls[l] > 0 -> "released"
      [] released[l] /\ (CallOf(l) # "none" \/ (hostPh # "idle" /\ hostL = l)) -> "leaving"
      [] released[l] -> "released"
      [] OTHER -> "gone"

S == INSTANCE AppTransportService WITH
        st <- [l \in Links |-> StOf(l)],
        call <- [l \in Links |-> CallOf(l)],
        openCalled <- openCalled,
        closeCalled <- [l \in Links |-> closeCalls[l] > 0],
        wanted <- wanted, taken <- taken, offEnd <- offEnd,
        blockedAns <- blockedAns, writableSince <- writableSince, failedAns <- fatal,
        handed <- handed, read <- read, given <- given,
        refusedFull <- refusedFull,
        drainOwed <- [l \in Links |-> drainDue[l] \/ (hostPh = "drained" /\ hostL = l)]

Refines == S!Spec
====
