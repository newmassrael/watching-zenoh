---- MODULE AppTransport ----
(***************************************************************************)
(* How a session keeps the promise of AppTransportService (SCE ADR 0115,   *)
(* D2): the table of a transport's links                                   *)
(* (crates/wz-session-core/src/app_link_table.rs), the machine of each     *)
(* link (sources/session/app_link.scxml), the host that takes what is due  *)
(* from the table and calls the program outside the table's lock, the      *)
(* session's writers and reader, listeners and the links the program       *)
(* accepts on them, and the program as environment.                        *)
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
(* A link that ends keeps whether it came up first (Closing and Closed, or *)
(* Withdrawing and Refused), so the answer to an open the session waits on *)
(* is the same however late it asks (OpenAnswerKept).                      *)
(*                                                                         *)
(* The program may tell a link's end before the session lets the link go,  *)
(* and no close is owed, or while it does, and the close owed stays        *)
(* (CloseOwedByLetGo, CloseOwedUntilClosed).                               *)
(*                                                                         *)
(* Parts, each a constant a configuration sets FALSE and must fail without *)
(* (README.md says what each keeps and what fails):                       *)
(*   SeeWritables, ResumeAtOffset, OneCallPerLink, RefuseTakesNothing,     *)
(*   DrainedAtHalf, NoCloseOnGone, FreeWhenNoCallOut, ReleaseOwesNoDrained, *)
(*   AcceptOnlyOnUpListener, ReleaseAcceptedWithListener,                  *)
(*   ListenerCarriesNothing.                                               *)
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
    \* @type: Set(Str);
    Links,
    \* @type: Set(Str);
    Datagram,
    \* @type: Int;
    MaxOut,
    \* @type: Int;
    MaxIn,
    \* @type: Int;
    Queue,
    \* the session's writers: tasks that each send on one link at a time
    \* @type: Set(Str);
    Writers,
    \* the most would-blocks the program answers on a link, so that it takes bytes in the end
    \* @type: Int;
    MaxBlocks,
    \* the most writables the program reports on a link that it did not owe
    \* @type: Int;
    MaxSpurious,
    \* how a ticket sees a writable, and the modulus of the counter
    \* @type: Str;
    WritableMark,
    \* @type: Int;
    WrapAt,
    \* a value that names no link (a model value)
    \* @type: Str;
    NoLink,
    \* the parts
    \* @type: Bool;
    SeeWritables,
    \* @type: Bool;
    ResumeAtOffset,
    \* @type: Bool;
    OneCallPerLink,
    \* @type: Bool;
    RefuseTakesNothing,
    \* @type: Bool;
    DrainedAtHalf,
    \* @type: Bool;
    NoCloseOnGone,
    \* @type: Bool;
    FreeWhenNoCallOut,
    \* @type: Bool;
    ReleaseOwesNoDrained,
    \* the listeners (a stream or a datagram listener: carries nothing itself), the links the
    \* program may accept, and the listener each is accepted on
    \* @type: Set(Str);
    Listeners,
    \* @type: Set(Str);
    Accepts,
    \* @type: Str -> Str;
    AcceptedOn,
    \* the parts of accepting
    \* @type: Bool;
    AcceptOnlyOnUpListener,
    \* @type: Bool;
    ReleaseAcceptedWithListener,
    \* @type: Bool;
    ListenerCarriesNothing,
    \* the cooperative engine's stream writers: what the program does not take is held in the
    \* link's remainder, whose front run is lent to one writer, offered, and given back by what the
    \* program took (the tokio engine's writer keeps its own offset instead)
    \* @type: Bool;
    Coop,
    \* the parts of the remainder
    \* @type: Bool;
    OneLender,
    \* @type: Bool;
    KeepLentRow

Parts == {SeeWritables, ResumeAtOffset, OneCallPerLink, RefuseTakesNothing, DrainedAtHalf,
          NoCloseOnGone, FreeWhenNoCallOut, ReleaseOwesNoDrained, AcceptOnlyOnUpListener,
          ReleaseAcceptedWithListener, ListenerCarriesNothing, OneLender, KeepLentRow}

ASSUME /\ Datagram \subseteq Links /\ MaxOut \in Nat /\ MaxIn \in Nat /\ Queue \in Nat \ {0}
       /\ MaxBlocks \in Nat /\ MaxSpurious \in Nat /\ WrapAt \in Nat \ {0}
       /\ WritableMark \in {"flag", "counter"} /\ NoLink \notin Links
       /\ \A b \in Parts : b \in BOOLEAN /\ Coop \in BOOLEAN
       /\ Listeners \subseteq Links /\ Accepts \subseteq Links /\ Listeners \cap Accepts = {}
       /\ Listeners \cap Datagram = {} /\ AcceptedOn \in [Accepts -> Listeners]

\* For configurations: every link the program may accept is accepted on one listener.
AcceptedOnOne == [a \in Accepts |-> CHOOSE x \in Listeners : TRUE]

Machine == {"None", "Opening", "Open", "Blocked", "Closing", "Closed", "Withdrawing", "Refused"}
\* A link gone or going, and one ended, whether or not it came up first: Closing and Closed are a
\* link's that came up, Withdrawing and Refused one's that never did.
Gone == {"Closing", "Closed", "Withdrawing", "Refused"}
Ended == {"Closed", "Refused"}
Answers == {"took", "block", "closed", "failed"}

VARIABLES
    \* The table: each link's machine, whether the session let it go, whether its row is free, its
    \* close and its drained owed to the program, its send flag, and how it sees writables. The
    \* program's calls out on each link: how many, and which; and how many the table counts out,
    \* from the call it let through to the answer it heard. The session's open was called; how
    \* many closes it called; the program's open answered and not yet heard. The host: the item it
    \* took from the table and has not finished, and its link. The session's bytes: written, the
    \* offset its writers send from, the last byte the last send let through offered. Each
    \* writer's send. The program: bytes taken, would-blocks answered, a writable owed, writables
    \* reported not owed, an open answered pending and not resolved. Ghosts the promise reads.
    \* Incoming: bytes the table took, read, a refusal for full not yet read down, the program
    \* waiting to be told drained, and the bytes the program handed that were taken.
    \* @type: Str -> Str;
    m,
    \* @type: Str -> Bool;
    released,
    \* @type: Str -> Bool;
    freed,
    \* @type: Str -> Bool;
    closeDue,
    \* @type: Str -> Bool;
    drainDue,
    \* @type: Str -> Bool;
    sending,
    \* @type: Str -> Int;
    writables,
    \* @type: Str -> Bool;
    sinceBegin,
    \* @type: Str -> Int;
    calls,
    \* @type: Str -> Bool;
    openOut,
    \* @type: Str -> Bool;
    closeOut,
    \* @type: Str -> Bool;
    drainOut,
    \* @type: Str -> Int;
    tcalls,
    \* @type: Str -> Bool;
    openCalled,
    \* @type: Str -> Int;
    closeCalls,
    \* @type: Str -> Str;
    openAns,
    \* @type: Str;
    hostPh,
    \* @type: Str;
    hostL,
    \* @type: Str -> Int;
    wanted,
    \* @type: Str -> Int;
    off,
    \* @type: Str -> Int;
    offEnd,
    \* @type: Str -> {ph: Str, l: Str, seen: Int, s: Int, n: Int, ans: Str, k: Int};
    tk,
    \* @type: Str -> Int;
    taken,
    \* @type: Str -> Int;
    blocks,
    \* @type: Str -> Bool;
    owesWritable,
    \* @type: Str -> Int;
    spurious,
    \* @type: Str -> Bool;
    pendingOpen,
    \* @type: Str -> Bool;
    blockedAns,
    \* @type: Str -> Bool;
    writableSince,
    \* @type: Str -> Bool;
    fatal,
    \* @type: Str -> Int;
    handed,
    \* @type: Str -> Int;
    read,
    \* @type: Str -> Bool;
    refusedFull,
    \* @type: Str -> Bool;
    waitsDrained,
    \* @type: Str -> Int;
    given,
    \* a link the program accepted on a listener that the session has not taken (accepted_by)
    \* @type: Str -> Bool;
    waiting,
    \* the front run of the link's remainder is lent to a writer
    \* @type: Str -> Bool;
    lent

tableV == <<m, released, freed, closeDue, drainDue, sending, writables, sinceBegin, waiting, lent>>
callV == <<calls, openOut, closeOut, drainOut, tcalls, openCalled, closeCalls, openAns>>
\* @type: <<Str, Str>>;
hostV == <<hostPh, hostL>>
sessV == <<wanted, off, offEnd, tk>>
progV == <<taken, blocks, owesWritable, spurious, pendingOpen>>
\* @type: <<Str -> Bool, Str -> Bool, Str -> Bool>>;
ghostV == <<blockedAns, writableSince, fatal>>
inV == <<handed, read, refusedFull, waitsDrained, given>>
vars == <<tableV, callV, hostV, sessV, progV, ghostV, inV>>

\* A writer's send: idle; lent the front run of a remainder (the cooperative engine), from s;
\* out to the program; back with its answer; heard by the table, the run not yet given back.
Ticket == [ph : {"idle", "lent", "out", "back", "heard"}, l : Links \cup {NoLink},
           seen : 0..(WrapAt - 1), s : 0..MaxOut, n : 0..MaxOut, ans : Answers \cup {"none"},
           k : 0..MaxOut]
IdleTicket == [ph |-> "idle", l |-> NoLink, seen |-> 0, s |-> 0, n |-> 0, ans |-> "none", k |-> 0]

TV1 == m \in [Links -> Machine]
TV2 == released \in [Links -> BOOLEAN]
TV3 == freed \in [Links -> BOOLEAN]
TV4 == closeDue \in [Links -> BOOLEAN]
TV5 == drainDue \in [Links -> BOOLEAN]
TV6 == sending \in [Links -> BOOLEAN]
TV7 == writables \in [Links -> 0..(WrapAt - 1)]
TV8 == sinceBegin \in [Links -> BOOLEAN]
TV9 == calls \in [Links -> Nat]
TV10 == openOut \in [Links -> BOOLEAN]
TV11 == closeOut \in [Links -> BOOLEAN]
TV12 == drainOut \in [Links -> BOOLEAN]
TV13 == tcalls \in [Links -> Nat]
TV14 == openCalled \in [Links -> BOOLEAN]
TV15 == closeCalls \in [Links -> Nat]
TV16 == openAns \in [Links -> {"none", "up", "pending", "refused"}]
TV17 == hostPh \in {"idle", "close", "drained"}
TV18 == hostL \in Links \cup {NoLink}
TV19 == wanted \in [Links -> 0..MaxOut]
TV20 == off \in [Links -> 0..MaxOut]
TV21 == offEnd \in [Links -> 0..MaxOut]
TV22 == tk \in [Writers -> Ticket]
TV23 == taken \in [Links -> Nat]
TV24 == blocks \in [Links -> 0..MaxBlocks]
TV25 == owesWritable \in [Links -> BOOLEAN]
TV26 == spurious \in [Links -> 0..MaxSpurious]
TV27 == pendingOpen \in [Links -> BOOLEAN]
TV28 == blockedAns \in [Links -> BOOLEAN]
TV29 == writableSince \in [Links -> BOOLEAN]
TV30 == fatal \in [Links -> BOOLEAN]
TV31 == handed \in [Links -> Nat]
TV32 == read \in [Links -> Nat]
TV33 == refusedFull \in [Links -> BOOLEAN]
TV34 == waitsDrained \in [Links -> BOOLEAN]
TV35 == given \in [Links -> 0..MaxIn]
TV36 == waiting \in [Links -> BOOLEAN]
TV37 == lent \in [Links -> BOOLEAN]

TypeOK ==
    /\ TV1
    /\ TV2
    /\ TV3
    /\ TV4
    /\ TV5
    /\ TV6
    /\ TV7
    /\ TV8
    /\ TV9
    /\ TV10
    /\ TV11
    /\ TV12
    /\ TV13
    /\ TV14
    /\ TV15
    /\ TV16
    /\ TV17
    /\ TV18
    /\ TV19
    /\ TV20
    /\ TV21
    /\ TV22
    /\ TV23
    /\ TV24
    /\ TV25
    /\ TV26
    /\ TV27
    /\ TV28
    /\ TV29
    /\ TV30
    /\ TV31
    /\ TV32
    /\ TV33
    /\ TV34
    /\ TV35
    /\ TV36
    /\ TV37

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
    /\ waiting = [l \in Links |-> FALSE]
    /\ lent = [l \in Links |-> FALSE]

\* The table holds the link: the program's calls on it are answered by its state, not unknown.
Held(l) == m[l] # "None" /\ ~freed[l]

\* The program has the link's handle: it was asked to open it, or it accepted it.
Named(l) == IF l \in Accepts THEN m[l] # "None" ELSE openCalled[l]

\* is_done: the link is let go, closed, and its row owes nothing; with FreeWhenNoCallOut, nothing
\* includes a call of the program's the table let through on the link (an open, a send, a close
\* or a drained the host took) and has not heard the end of (tc).
\* @type: (Str, Str, Bool, Bool, Bool, Str, Str, Int) => Bool;
Done(l, mv, rel, cd, dd, hp, hl, tc) ==
    /\ rel /\ mv \in Ended /\ ~cd /\ ~dd
    /\ FreeWhenNoCallOut => tc = 0
    /\ KeepLentRow => ~lent[l]

\* The table lets a call of the program's through on a link: with OneCallPerLink, only when it
\* counts none out there; without, the send flag alone keeps two sends apart.
MayCall(l) == IF OneCallPerLink THEN tcalls[l] = 0 ELSE TRUE

\* A writable the send's ticket did not see.
\* @type: (Str, {ph: Str, l: Str, seen: Int, s: Int, n: Int, ans: Str, k: Int}) => Bool;
SawNewWritable(l, t) ==
    IF WritableMark = "flag" THEN sinceBegin[l] ELSE writables[l] # t.seen

(***************************************************************************)
(* The session                                                             *)
(***************************************************************************)
Reserve(l) ==
    /\ m[l] = "None" /\ l \notin Accepts
    /\ m' = [m EXCEPT ![l] = "Opening"]
    /\ UNCHANGED <<released, freed, closeDue, drainDue, sending, writables, sinceBegin>>
    /\ UNCHANGED <<calls, openOut, closeOut, drainOut, tcalls, openCalled, closeCalls, openAns,
                      hostPh, hostL, wanted, off, offEnd, tk, taken, blocks, owesWritable,
                      spurious, pendingOpen, blockedAns, writableSince, fatal, handed, read,
                      refusedFull, waitsDrained, given>>
    /\ UNCHANGED <<waiting, lent>>

Write(l) ==
    /\ Held(l) /\ ~released[l] /\ ~waiting[l] /\ l \notin Listeners /\ wanted[l] < MaxOut
    /\ Coop => wanted[l] - off[l] < Queue
    /\ wanted' = [wanted EXCEPT ![l] = @ + 1]
    /\ UNCHANGED <<off, offEnd, tk>>
    /\ UNCHANGED <<m, released, freed, closeDue, drainDue, sending, writables, sinceBegin, calls,
                      openOut, closeOut, drainOut, tcalls, openCalled, closeCalls, openAns,
                      hostPh, hostL, taken, blocks, owesWritable, spurious, pendingOpen,
                      blockedAns, writableSince, fatal, handed, read, refusedFull, waitsDrained,
                      given>>
    /\ UNCHANGED <<waiting, lent>>

OpenCall(l) ==
    /\ m[l] = "Opening" /\ ~released[l] /\ ~openCalled[l] /\ MayCall(l)
    /\ calls' = [calls EXCEPT ![l] = @ + 1]
    /\ tcalls' = [tcalls EXCEPT ![l] = @ + 1]
    /\ openOut' = [openOut EXCEPT ![l] = TRUE]
    /\ openCalled' = [openCalled EXCEPT ![l] = TRUE]
    /\ UNCHANGED <<closeOut, drainOut, closeCalls, openAns>>
    /\ UNCHANGED <<m, released, freed, closeDue, drainDue, sending, writables, sinceBegin,
                      hostPh, hostL, wanted, off, offEnd, tk, taken, blocks, owesWritable,
                      spurious, pendingOpen, blockedAns, writableSince, fatal, handed, read,
                      refusedFull, waitsDrained, given>>
    /\ UNCHANGED <<waiting, lent>>

\* The table hears what the program's open answered; a report the program made first stands.
OpenHeard(l) ==
    /\ openAns[l] # "none"
    /\ openAns' = [openAns EXCEPT ![l] = "none"]
    /\ tcalls' = [tcalls EXCEPT ![l] = @ - 1]
    /\ LET mv == IF m[l] # "Opening" THEN m[l]
                 ELSE CASE openAns[l] = "up" -> "Open"
                        [] openAns[l] = "refused" -> "Refused"
                        [] OTHER -> m[l]
       IN /\ m' = [m EXCEPT ![l] = mv]
          /\ freed' = [freed EXCEPT ![l] = @ \/ (FreeWhenNoCallOut /\
                         Done(l, mv, released[l], closeDue[l], drainDue[l], hostPh, hostL,
                              tcalls[l] - 1))]
    /\ UNCHANGED <<released, closeDue, drainDue, sending, writables, sinceBegin>>
    /\ UNCHANGED <<calls, openOut, closeOut, drainOut, openCalled, closeCalls>>
    /\ UNCHANGED <<hostPh, hostL, wanted, off, offEnd, tk, taken, blocks, owesWritable, spurious,
                      pendingOpen, blockedAns, writableSince, fatal, handed, read, refusedFull,
                      waitsDrained, given>>
    /\ UNCHANGED <<waiting, lent>>

BeginSend(w, l) ==
    /\ ~Coop /\ tk[w].ph = "idle"
    /\ Held(l) /\ m[l] = "Open" /\ off[l] < wanted[l] /\ l \notin Listeners
    /\ ~sending[l] /\ MayCall(l)
    /\ sending' = [sending EXCEPT ![l] = TRUE]
    /\ sinceBegin' = [sinceBegin EXCEPT ![l] = FALSE]
    /\ \E n \in 1..(wanted[l] - off[l]) :
          /\ tk' = [tk EXCEPT ![w] = [ph |-> "out", l |-> l, seen |-> writables[l], s |-> off[l],
                                       n |-> n, ans |-> "none", k |-> 0]]
          /\ offEnd' = [offEnd EXCEPT ![l] = off[l] + n]
    /\ calls' = [calls EXCEPT ![l] = @ + 1]
    /\ tcalls' = [tcalls EXCEPT ![l] = @ + 1]
    /\ writableSince' = [writableSince EXCEPT ![l] = FALSE]
    /\ blockedAns' = [blockedAns EXCEPT ![l] = FALSE]
    /\ UNCHANGED <<m, released, freed, closeDue, drainDue, writables>>
    /\ UNCHANGED <<openOut, closeOut, drainOut, openCalled, closeCalls, openAns>>
    /\ UNCHANGED <<wanted, off, fatal>>
    /\ UNCHANGED <<hostPh, hostL, taken, blocks, owesWritable, spurious, pendingOpen, handed,
                      read, refusedFull, waitsDrained, given>>
    /\ UNCHANGED <<waiting, lent>>

\* send_answered: the table hears what the program's send answered.
SendAnswered(w) ==
    /\ ~Coop /\ tk[w].ph = "back"
    /\ LET t == tk[w]
           l == t.l
           live == ~freed[l] /\ m[l] \notin Gone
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
    /\ UNCHANGED <<hostPh, hostL, wanted, offEnd, taken, blocks, owesWritable, spurious,
                      pendingOpen, blockedAns, writableSince, fatal, handed, read, refusedFull,
                      waitsDrained, given>>
    /\ UNCHANGED <<waiting, lent>>

\* The cooperative engine: a writer is lent the front run of the link's remainder (lend_remainder).
\* With OneLender, none is lent while another writer holds it.
Lend(w, l) ==
    /\ Coop /\ tk[w].ph = "idle"
    /\ Held(l) /\ off[l] < wanted[l] /\ l \notin Listeners
    /\ OneLender => ~lent[l]
    /\ lent' = [lent EXCEPT ![l] = TRUE]
    /\ \E n \in 1..(wanted[l] - off[l]) :
          tk' = [tk EXCEPT ![w] = [ph |-> "lent", l |-> l, seen |-> 0, s |-> off[l], n |-> n,
                                   ans |-> "none", k |-> 0]]
    /\ UNCHANGED <<m, released, freed, closeDue, drainDue, sending, writables, sinceBegin,
                      waiting, calls, openOut, closeOut, drainOut, tcalls, openCalled, closeCalls,
                      openAns, hostPh, hostL, wanted, off, offEnd, taken, blocks, owesWritable,
                      spurious, pendingOpen, blockedAns, writableSince, fatal, handed, read,
                      refusedFull, waitsDrained, given>>

\* The lent run is offered: the table lets the send through as begin_send does, from the run's
\* start.
CoopBeginSend(w) ==
    /\ Coop /\ tk[w].ph = "lent"
    /\ LET t == tk[w]
           l == t.l
       IN /\ Held(l) /\ m[l] = "Open" /\ l \notin Listeners /\ ~sending[l] /\ MayCall(l)
          /\ sending' = [sending EXCEPT ![l] = TRUE]
          /\ sinceBegin' = [sinceBegin EXCEPT ![l] = FALSE]
          /\ tk' = [tk EXCEPT ![w] = [t EXCEPT !.ph = "out", !.seen = writables[l]]]
          /\ offEnd' = [offEnd EXCEPT ![l] = t.s + t.n]
          /\ calls' = [calls EXCEPT ![l] = @ + 1]
          /\ tcalls' = [tcalls EXCEPT ![l] = @ + 1]
          /\ writableSince' = [writableSince EXCEPT ![l] = FALSE]
          /\ blockedAns' = [blockedAns EXCEPT ![l] = FALSE]
    /\ UNCHANGED <<m, released, freed, closeDue, drainDue, writables, waiting, lent>>
    /\ UNCHANGED <<openOut, closeOut, drainOut, openCalled, closeCalls, openAns>>
    /\ UNCHANGED <<wanted, off, fatal>>
    /\ UNCHANGED <<hostPh, hostL, taken, blocks, owesWritable, spurious, pendingOpen, handed,
                      read, refusedFull, waitsDrained, given>>

\* The table hears the answer as send_answered does; the run stays lent until it is given back.
CoopSendAnswered(w) ==
    /\ Coop /\ tk[w].ph = "back"
    /\ LET t == tk[w]
           l == t.l
           live == ~freed[l] /\ m[l] \notin Gone
           newM == CASE ~live -> m
                     [] t.ans = "took" /\ l \in Datagram /\ t.k < t.n /\ m[l] = "Open" ->
                            [m EXCEPT ![l] = "Closed"]
                     [] t.ans = "block" /\ ~(SeeWritables /\ SawNewWritable(l, t))
                            /\ m[l] = "Open" -> [m EXCEPT ![l] = "Blocked"]
                     [] t.ans \in {"closed", "failed"} /\ m[l] = "Open" ->
                            [m EXCEPT ![l] = "Closed"]
                     [] OTHER -> m
       IN /\ tk' = [tk EXCEPT ![w] = [t EXCEPT !.ph = "heard"]]
          /\ sending' = IF freed[l] THEN sending ELSE [sending EXCEPT ![l] = FALSE]
          /\ m' = newM
          /\ tcalls' = [tcalls EXCEPT ![l] = @ - 1]
          /\ freed' = [freed EXCEPT ![l] = @ \/ (FreeWhenNoCallOut /\
                         Done(l, newM[l], released[l], closeDue[l], drainDue[l], hostPh, hostL,
                              tcalls[l] - 1))]
    /\ UNCHANGED <<released, closeDue, drainDue, writables, sinceBegin, waiting, lent>>
    /\ UNCHANGED <<calls, openOut, closeOut, drainOut, openCalled, closeCalls, openAns>>
    /\ UNCHANGED <<hostPh, hostL, wanted, off, offEnd, taken, blocks, owesWritable, spurious,
                      pendingOpen, blockedAns, writableSince, fatal, handed, read, refusedFull,
                      waitsDrained, given>>

\* The run comes back (give_back_remainder): what the program took leaves the remainder; a run
\* the table did not let through, or answered other than taken, comes back whole. A row whose
\* link ended while the run was out is freed now.
GiveBack(w) ==
    /\ Coop /\ tk[w].ph \in {"lent", "heard"}
    /\ LET t == tk[w]
           l == t.l
           k == IF t.ph = "heard" /\ t.ans = "took" THEN t.k ELSE 0
       IN /\ off' = [off EXCEPT ![l] = @ + (IF ResumeAtOffset THEN k ELSE 0)]
          /\ lent' = [lent EXCEPT ![l] = FALSE]
          /\ tk' = [tk EXCEPT ![w] = IdleTicket]
          /\ freed' = [freed EXCEPT ![l] = @ \/ (released[l] /\ m[l] \in Ended /\ ~closeDue[l]
                                                  /\ ~drainDue[l] /\ tcalls[l] = 0)]
    /\ UNCHANGED <<m, released, closeDue, drainDue, sending, writables, sinceBegin, waiting>>
    /\ UNCHANGED <<calls, openOut, closeOut, drainOut, tcalls, openCalled, closeCalls, openAns,
                      hostPh, hostL, wanted, offEnd, taken, blocks, owesWritable, spurious,
                      pendingOpen, blockedAns, writableSince, fatal, handed, read, refusedFull,
                      waitsDrained, given>>

\* The session reads one byte the table took. A link read down to half of its bound after it
\* refused the program for being full owes the program drained.
SessionRead(l) ==
    /\ Held(l) /\ ~released[l] /\ ~waiting[l] /\ read[l] < handed[l]
    /\ read' = [read EXCEPT ![l] = @ + 1]
    /\ IF DrainedAtHalf /\ refusedFull[l] /\ 2 * (handed[l] - (read[l] + 1)) <= Queue
       THEN /\ refusedFull' = [refusedFull EXCEPT ![l] = FALSE]
            /\ drainDue' = [drainDue EXCEPT ![l] = TRUE]
       ELSE UNCHANGED <<refusedFull, drainDue>>
    /\ UNCHANGED <<m, released, freed, closeDue, sending, writables, sinceBegin>>
    /\ UNCHANGED <<handed, waitsDrained, given>>
    /\ UNCHANGED <<calls, openOut, closeOut, drainOut, tcalls, openCalled, closeCalls, openAns,
                      hostPh, hostL, wanted, off, offEnd, tk, taken, blocks, owesWritable,
                      spurious, pendingOpen, blockedAns, writableSince, fatal>>
    /\ UNCHANGED <<waiting, lent>>

\* The session lets the link go: the machine's session.close; a closed link is freed when it owes
\* nothing. Letting a listener go lets go, in the same step, every link accepted on it that the
\* session never took (close_accepted_of).
Orphans(l) ==
    IF ReleaseAcceptedWithListener THEN {a \in Accepts : waiting[a] /\ AcceptedOn[a] = l} ELSE {}
RelM(j) == IF m[j] = "Opening" THEN "Withdrawing"
           ELSE IF m[j] \in {"Open", "Blocked"} THEN "Closing"
           ELSE m[j]
RelCd(j) == IF m[j] \in Ended THEN (closeDue[j] \/ ~NoCloseOnGone) ELSE TRUE
RelDd(j) == IF ReleaseOwesNoDrained THEN FALSE ELSE drainDue[j]

Release(l) ==
    /\ m[l] # "None" /\ ~released[l] /\ ~freed[l] /\ ~waiting[l]
    /\ LET Rel == {l} \cup Orphans(l)
       IN /\ released' = [j \in Links |-> IF j \in Rel THEN TRUE ELSE released[j]]
          /\ m' = [j \in Links |-> IF j \in Rel THEN RelM(j) ELSE m[j]]
          /\ closeDue' = [j \in Links |-> IF j \in Rel THEN RelCd(j) ELSE closeDue[j]]
          /\ drainDue' = [j \in Links |-> IF j \in Rel THEN RelDd(j) ELSE drainDue[j]]
          /\ refusedFull' = [j \in Links |-> IF j \in Rel /\ ReleaseOwesNoDrained THEN FALSE
                                               ELSE refusedFull[j]]
          /\ freed' = [j \in Links |-> IF j \in Rel
                                        THEN Done(j, RelM(j), TRUE, RelCd(j), RelDd(j), hostPh,
                                                  hostL, tcalls[j])
                                        ELSE freed[j]]
          /\ waiting' = [j \in Links |-> IF j \in Rel THEN FALSE ELSE waiting[j]]
    /\ UNCHANGED <<sending, writables, sinceBegin, lent>>
    /\ UNCHANGED <<handed, read, waitsDrained, given>>
    /\ UNCHANGED <<calls, openOut, closeOut, drainOut, tcalls, openCalled, closeCalls, openAns,
                      hostPh, hostL, wanted, off, offEnd, tk, taken, blocks, owesWritable,
                      spurious, pendingOpen, blockedAns, writableSince, fatal>>

\* The session takes the oldest link accepted on a listener whose row is still there
\* (next_accepted).
TakeAccept(a) ==
    /\ waiting[a] /\ ~freed[AcceptedOn[a]]
    /\ waiting' = [waiting EXCEPT ![a] = FALSE]
    /\ UNCHANGED <<m, released, freed, closeDue, drainDue, sending, writables, sinceBegin, lent>>
    /\ UNCHANGED <<calls, openOut, closeOut, drainOut, tcalls, openCalled, closeCalls, openAns,
                      hostPh, hostL, wanted, off, offEnd, tk, taken, blocks, owesWritable,
                      spurious, pendingOpen, blockedAns, writableSince, fatal, handed, read,
                      refusedFull, waitsDrained, given>>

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
    /\ UNCHANGED <<wanted, off, offEnd, tk, taken, blocks, owesWritable, spurious, pendingOpen,
                      blockedAns, writableSince, fatal, handed, read, refusedFull, waitsDrained,
                      given>>
    /\ UNCHANGED <<waiting, lent>>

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
    /\ UNCHANGED <<wanted, off, offEnd, tk, taken, blocks, owesWritable, spurious, pendingOpen,
                      blockedAns, writableSince, fatal, handed, read, refusedFull, waitsDrained,
                      given>>
    /\ UNCHANGED <<waiting, lent>>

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
    /\ UNCHANGED <<m, released, freed, closeDue, drainDue, sending, writables, sinceBegin,
                      wanted, off, offEnd, tk, taken, blocks, owesWritable, spurious,
                      pendingOpen, blockedAns, writableSince, fatal, handed, read, refusedFull,
                      waitsDrained, given>>
    /\ UNCHANGED <<waiting, lent>>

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
    /\ UNCHANGED <<m, released, freed, closeDue, drainDue, sending, writables, sinceBegin,
                      hostPh, hostL, wanted, off, offEnd, tk, blockedAns, writableSince, fatal,
                      handed, read, refusedFull, waitsDrained, given>>
    /\ UNCHANGED <<waiting, lent>>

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
    /\ UNCHANGED <<m, released, freed, closeDue, drainDue, sending, writables, sinceBegin,
                      hostPh, hostL, wanted, off, offEnd, handed, read, refusedFull,
                      waitsDrained, given>>
    /\ UNCHANGED <<waiting, lent>>

\* The program's close returns, and the host reports it (close_done).
ProgramCloseReturns(l) ==
    /\ closeOut[l]
    /\ closeOut' = [closeOut EXCEPT ![l] = FALSE]
    /\ calls' = [calls EXCEPT ![l] = @ - 1]
    /\ tcalls' = [tcalls EXCEPT ![l] = @ - 1]
    /\ LET mv == IF m[l] = "Closing" THEN "Closed"
                 ELSE IF m[l] = "Withdrawing" THEN "Refused"
                 ELSE m[l]
       IN /\ m' = [m EXCEPT ![l] = mv]
          /\ closeDue' = [closeDue EXCEPT ![l] = FALSE]
          /\ freed' = [freed EXCEPT ![l] = @ \/ Done(l, mv, released[l], FALSE, drainDue[l],
                                                       hostPh, hostL, tcalls[l] - 1)]
    /\ waitsDrained' = [waitsDrained EXCEPT ![l] = FALSE]
    /\ UNCHANGED <<released, drainDue, sending, writables, sinceBegin>>
    /\ UNCHANGED <<openOut, drainOut, openCalled, closeCalls, openAns>>
    /\ UNCHANGED <<handed, read, refusedFull, given>>
    /\ UNCHANGED <<hostPh, hostL, wanted, off, offEnd, tk, taken, blocks, owesWritable, spurious,
                      pendingOpen, blockedAns, writableSince, fatal>>
    /\ UNCHANGED <<waiting, lent>>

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
    /\ UNCHANGED <<hostPh, hostL, wanted, off, offEnd, tk, taken, blocks, owesWritable, spurious,
                      pendingOpen, blockedAns, writableSince, fatal>>
    /\ UNCHANGED <<waiting, lent>>

\* The program says the link it was asked to open is up.
Connected(l) ==
    /\ Held(l) /\ m[l] = "Opening" /\ openCalled[l]
    /\ m' = [m EXCEPT ![l] = "Open"]
    /\ pendingOpen' = [pendingOpen EXCEPT ![l] = FALSE]
    /\ UNCHANGED <<released, freed, closeDue, drainDue, sending, writables, sinceBegin>>
    /\ UNCHANGED <<taken, blocks, owesWritable, spurious>>
    /\ UNCHANGED <<calls, openOut, closeOut, drainOut, tcalls, openCalled, closeCalls, openAns,
                      hostPh, hostL, wanted, off, offEnd, tk, blockedAns, writableSince, fatal,
                      handed, read, refusedFull, waitsDrained, given>>
    /\ UNCHANGED <<waiting, lent>>

\* The program says the link is gone (or its open failed): ended as one that came up, or as one
\* that never did, as it stood.
EndOf(l) == IF m[l] \in {"Opening", "Withdrawing"} THEN "Refused" ELSE "Closed"

ProgramClosed(l) ==
    /\ Held(l) /\ m[l] \notin Ended /\ Named(l)
    /\ m' = [m EXCEPT ![l] = EndOf(l)]
    /\ pendingOpen' = [pendingOpen EXCEPT ![l] = FALSE]
    /\ freed' = [freed EXCEPT ![l] = Done(l, EndOf(l), released[l], closeDue[l], drainDue[l],
                                         hostPh, hostL, tcalls[l])]
    /\ UNCHANGED <<released, closeDue, drainDue, sending, writables, sinceBegin>>
    /\ UNCHANGED <<taken, blocks, owesWritable, spurious>>
    /\ UNCHANGED <<calls, openOut, closeOut, drainOut, tcalls, openCalled, closeCalls, openAns,
                      hostPh, hostL, wanted, off, offEnd, tk, blockedAns, writableSince, fatal,
                      handed, read, refusedFull, waitsDrained, given>>
    /\ UNCHANGED <<waiting, lent>>

\* The program says the link takes bytes again: the writable it owes after a would-block, or one
\* it did not owe.
Writable(l) ==
    /\ Held(l) /\ m[l] \notin Ended
    /\ owesWritable[l] \/ spurious[l] < MaxSpurious
    /\ owesWritable' = [owesWritable EXCEPT ![l] = FALSE]
    /\ spurious' = IF owesWritable[l] THEN spurious ELSE [spurious EXCEPT ![l] = @ + 1]
    /\ writables' = [writables EXCEPT ![l] = (@ + 1) % WrapAt]
    /\ sinceBegin' = [sinceBegin EXCEPT ![l] = TRUE]
    /\ writableSince' = [writableSince EXCEPT ![l] = TRUE]
    /\ m' = IF m[l] = "Blocked" THEN [m EXCEPT ![l] = "Open"] ELSE m
    /\ UNCHANGED <<released, freed, closeDue, drainDue, sending>>
    /\ UNCHANGED <<taken, blocks, pendingOpen, blockedAns, fatal>>
    /\ UNCHANGED <<calls, openOut, closeOut, drainOut, tcalls, openCalled, closeCalls, openAns,
                      hostPh, hostL, wanted, off, offEnd, tk, handed, read, refusedFull,
                      waitsDrained, given>>
    /\ UNCHANGED <<waiting, lent>>

\* The program accepts a link on a listener the table holds: up from the start, waiting for the
\* session to take it. With AcceptOnlyOnUpListener, only on a listener that is up (a listener
\* opening is refused as not open, one closing or closed as closed).
Accept(a) ==
    /\ a \in Accepts /\ m[a] = "None" /\ Held(AcceptedOn[a])
    /\ AcceptOnlyOnUpListener => m[AcceptedOn[a]] \in {"Open", "Blocked"}
    /\ m' = [m EXCEPT ![a] = "Open"]
    /\ waiting' = [waiting EXCEPT ![a] = TRUE]
    /\ UNCHANGED <<released, freed, closeDue, drainDue, sending, writables, sinceBegin, lent>>
    /\ UNCHANGED <<calls, openOut, closeOut, drainOut, tcalls, openCalled, closeCalls, openAns,
                      hostPh, hostL, wanted, off, offEnd, tk, taken, blocks, owesWritable,
                      spurious, pendingOpen, blockedAns, writableSince, fatal, handed, read,
                      refusedFull, waitsDrained, given>>

\* The program hands in its next k bytes. A run refused as full the program hands in again once
\* told drained.
Hand(l) ==
    /\ Held(l) /\ Named(l) /\ ~waitsDrained[l] /\ given[l] < MaxIn
    /\ ListenerCarriesNothing => l \notin Listeners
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
    /\ UNCHANGED <<m, released, freed, closeDue, drainDue, sending, writables, sinceBegin, calls,
                      openOut, closeOut, drainOut, tcalls, openCalled, closeCalls, openAns,
                      hostPh, hostL, wanted, off, offEnd, tk, taken, blocks, owesWritable,
                      spurious, pendingOpen, blockedAns, writableSince, fatal>>
    /\ UNCHANGED <<waiting, lent>>

Next ==
    \/ \E l \in Links :
          \/ Reserve(l) \/ Write(l) \/ OpenCall(l) \/ OpenHeard(l) \/ SessionRead(l)
          \/ Release(l) \/ HostTakeClose(l) \/ HostTakeDrained(l)
          \/ ProgramOpenReturns(l) \/ ProgramCloseReturns(l) \/ ProgramDrainedReturns(l)
          \/ Connected(l) \/ ProgramClosed(l) \/ Writable(l) \/ Hand(l)
          \/ Accept(l) \/ TakeAccept(l)
          \/ \E w \in Writers : BeginSend(w, l)
    \/ HostCall
    \/ \E w \in Writers : SendAnswered(w) \/ ProgramSendReturns(w)
    \/ \E w \in Writers : CoopBeginSend(w) \/ CoopSendAnswered(w) \/ GiveBack(w)
    \/ \E w \in Writers, l \in Links : Lend(w, l)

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
          /\ WF_vars(TakeAccept(l))
    /\ WF_vars(HostCall)
    /\ \A w \in Writers : WF_vars(SendAnswered(w)) /\ WF_vars(ProgramSendReturns(w))
    /\ \A w \in Writers : WF_vars(CoopSendAnswered(w)) /\ WF_vars(GiveBack(w))
    /\ \A w \in Writers, l \in Links : WF_vars(Lend(w, l)) /\ WF_vars(CoopBeginSend(w))

LiveSpec == Spec /\ Fairness

\* A blocked link is not left blocked.
Unblocks == \A l \in Links : (m[l] = "Blocked") ~> (m[l] # "Blocked")
\* A program refused for being full is told drained, or its link is let go.
DrainedTold == \A l \in Links : waitsDrained[l] ~> (~waitsDrained[l] \/ released[l])
\* A link let go is in the end forgotten: its row is free and its handle unknown.
Forgotten == \A l \in Links : released[l] ~> freed[l]
\* A link accepted on a listener the session let go, and never taken, is let go too.
AcceptedLetGo == \A a \in Accepts : (waiting[a] /\ released[AcceptedOn[a]]) ~> ~waiting[a]

\* What the table answers a session waiting on a link's open (poll_open): up for a link that came
\* up, whatever happened to it since, whose end its reads then meet; refused for one that never
\* came up and is gone or going.
OpenAnswer(l) ==
    IF m[l] \in {"None", "Opening"} THEN "opening"
    ELSE IF m[l] \in {"Withdrawing", "Refused"} THEN "refused"
    ELSE "up"
\* An open's answer, once given, is the one a session that asks later reads: whether a dial came
\* up does not depend on when its session looks.
OpenAnswerKept ==
    [][\A l \in Links : OpenAnswer(l) # "opening" => OpenAnswer(l)' = OpenAnswer(l)]_vars

\* The session owes the program a close on l, or the program's close is out: due in the table,
\* taken by the host and not yet called, or called and not returned.
CloseOwed(l) == closeDue[l] \/ (hostPh = "close" /\ hostL = l) \/ closeOut[l]
\* Who closes a link is settled in the step that lets it go, by whether the table had heard its
\* end: a link not ended owes a close from that step, one that ended owes none, and at no other
\* step does a close come to be owed. What settles it is the table hearing the end, not the
\* program telling it: a send the program answered closed and the table has not heard yet leaves
\* its link not ended.
CloseOwedByLetGo ==
    [][\A l \in Links : (~CloseOwed(l) /\ CloseOwed(l)')
                          <=> (~released[l] /\ released'[l] /\ m[l] \notin Ended)]_vars
\* A close owed stays owed until the program's close returns, whatever the program says of the link
\* meanwhile: an end told on a link the session is letting go (Closing, Withdrawing) ends it and
\* takes nothing from what it owes. With CloseOnce, such a link is closed once.
CloseOwedUntilClosed ==
    [][\A l \in Links : (CloseOwed(l) /\ ~CloseOwed(l)') => closeOut[l]]_vars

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
\* A send offers the bytes from the one after the last the program took.
OfferFromTaken == \A w \in Writers : tk[w].ph = "out" => tk[w].s = taken[tk[w].l]
\* No row is freed while a run of its remainder is lent.
LentRowHeld == \A l \in Links : lent[l] => ~freed[l]
\* No call of the session's is out on a link whose handle is unknown.
NothingOnFreed == \A l \in Links : freed[l] => calls[l] = 0 /\ ~(hostPh # "idle" /\ hostL = l)

(***************************************************************************)
(* The inductive invariant: what every reachable state keeps, strong       *)
(* enough that each step keeps it (Apalache checks base, step and implies  *)
(* at the holding sizes; AppTransportProof.tla proves it for every size).  *)
(* Stated for the protocol with every part in and WritableMark = "flag".   *)
(***************************************************************************)
\* A writer's ticket is on l and not idle.
OnLink(w, l) == tk[w].ph \in {"out", "back"} /\ tk[w].l = l
\* A writer holds l's lent run (the cooperative engine), or its send on l is out or back.
Lends(w, l) == tk[w].ph # "idle" /\ tk[w].l = l
\* The calls the table counts out on l, by what holds them.
SendHeld(l) == \E w \in Writers : OnLink(w, l)
HostHolds(l) == hostPh # "idle" /\ hostL = l
Busy(l) == openOut[l] \/ openAns[l] # "none" \/ SendHeld(l) \/ HostHolds(l)
           \/ closeOut[l] \/ drainOut[l]
ProgramBusy(l) == openOut[l] \/ closeOut[l] \/ drainOut[l]
                  \/ \E w \in Writers : tk[w].ph = "out" /\ tk[w].l = l

G1 ==
    \A w \in Writers : tk[w].ph # "idle" => tk[w].l \in Links /\ tk[w].n >= 1

G2 ==
    \A w \in Writers : tk[w].ph = "idle" => tk[w] = IdleTicket

G3 ==
    \A w1, w2 \in Writers : \A l \in Links : OnLink(w1, l) /\ OnLink(w2, l) => w1 = w2

G4 ==
    \A w \in Writers : tk[w].ph = "back" => tk[w].ans # "none"

G5 ==
    \A w \in Writers : tk[w].ph = "out" => tk[w].ans = "none" /\ tk[w].k = 0

G6 ==
    \A w \in Writers : tk[w].ph = "back" /\ tk[w].ans = "took" => tk[w].k \in 1..tk[w].n

G7 ==
    \A w \in Writers : tk[w].ph = "back" /\ tk[w].ans # "took" => tk[w].k = 0

G8 ==
    hostPh = "idle" <=> hostL = NoLink

\* the cooperative engine's lent runs: one lender per link, and what a run's ticket holds
G9 ==
    \A w \in Writers : tk[w].ph \in {"lent", "heard"} => Coop

G10 ==
    \A w1, w2 \in Writers : \A l \in Links : Lends(w1, l) /\ Lends(w2, l) => w1 = w2

G11 ==
    \A w \in Writers : tk[w].ph = "heard" =>
           /\ tk[w].ans # "none"
           /\ tk[w].ans = "took" => tk[w].k \in 1..tk[w].n
           /\ tk[w].ans # "took" => tk[w].k = 0

G12 ==
    \A w \in Writers : tk[w].ph = "lent" => tk[w].ans = "none" /\ tk[w].k = 0

\* the calls the table counts out, and the calls of the program's out, one at most
\* @type: (Str) => Bool;
L1(l) ==
    tcalls[l] = (IF Busy(l) THEN 1 ELSE 0)

\* @type: (Str) => Bool;
L2(l) ==
    calls[l] = (IF ProgramBusy(l) THEN 1 ELSE 0)

\* @type: (Str) => Bool;
L3(l) ==
    openOut[l] => ~(openAns[l] # "none") /\ ~SendHeld(l) /\ ~HostHolds(l)
                    /\ ~closeOut[l] /\ ~drainOut[l]

\* @type: (Str) => Bool;
L4(l) ==
    openAns[l] # "none" => ~SendHeld(l) /\ ~HostHolds(l) /\ ~closeOut[l] /\ ~drainOut[l]

\* @type: (Str) => Bool;
L5(l) ==
    SendHeld(l) => ~HostHolds(l) /\ ~closeOut[l] /\ ~drainOut[l]

\* @type: (Str) => Bool;
L6(l) ==
    HostHolds(l) => ~closeOut[l] /\ ~drainOut[l]

\* @type: (Str) => Bool;
L7(l) ==
    ~(closeOut[l] /\ drainOut[l])

\* @type: (Str) => Bool;
L8(l) ==
    sending[l] = SendHeld(l)

\* @type: (Str) => Bool;
L9(l) ==
    openOut[l] \/ openAns[l] # "none" => openCalled[l]

\* a link not yet reserved holds nothing
\* @type: (Str) => Bool;
L10(l) ==
    m[l] = "None" => /\ ~released[l] /\ ~freed[l] /\ ~openCalled[l] /\ ~Busy(l)
                        /\ ~closeDue[l] /\ ~drainDue[l] /\ wanted[l] = 0 /\ off[l] = 0
                        /\ taken[l] = 0 /\ handed[l] = 0 /\ read[l] = 0
                        /\ given[l] = 0 /\ ~refusedFull[l] /\ ~waitsDrained[l]
                        /\ closeCalls[l] = 0

\* a send is let through on an open link, from the byte after the last one taken
\* @type: (Str) => Bool;
L11(l) ==
    \A w \in Writers : OnLink(w, l) =>
           /\ offEnd[l] = off[l] + tk[w].n /\ off[l] + tk[w].n <= wanted[l]
           /\ taken[l] = off[l] + tk[w].k

\* @type: (Str) => Bool;
L12(l) ==
    off[l] <= taken[l] /\ taken[l] <= wanted[l] /\ offEnd[l] <= wanted[l]

\* @type: (Str) => Bool;
L13(l) ==
    (m[l] \in {"Opening", "Open", "Blocked"} /\ ~SendHeld(l)
     /\ ~\E w \in Writers : tk[w].ph = "heard" /\ tk[w].l = l) => off[l] = taken[l]

\* @type: (Str) => Bool;
L14(l) ==
    off[l] <= offEnd[l]

\* nothing is sent or handed in before the link is up
\* @type: (Str) => Bool;
L15(l) ==
    m[l] \in {"None", "Opening"} =>
           /\ off[l] = 0 /\ taken[l] = 0 /\ offEnd[l] = 0 /\ ~fatal[l] /\ ~SendHeld(l)
           /\ ~owesWritable[l] /\ ~blockedAns[l] /\ blocks[l] = 0
           /\ handed[l] = 0 /\ given[l] = 0 /\ read[l] = 0 /\ ~refusedFull[l]
           /\ ~waitsDrained[l] /\ ~drainDue[l]

\* @type: (Str) => Bool;
L16(l) ==
    m[l] = "Blocked" => ~SendHeld(l) /\ owesWritable[l]

\* @type: (Str) => Bool;
L17(l) ==
    \A w \in Writers : OnLink(w, l) /\ tk[w].ph = "back" /\ tk[w].ans = "block"
                          /\ ~sinceBegin[l] => owesWritable[l]

\* the session's side of the link's end
\* @type: (Str) => Bool;
L18(l) ==
    m[l] \in {"Opening", "Open", "Blocked"} => ~released[l]

\* @type: (Str) => Bool;
L19(l) ==
    m[l] \in {"Closing", "Withdrawing"} => released[l]

\* @type: (Str) => Bool;
L20(l) ==
    ~released[l] => ~freed[l] /\ ~closeDue[l] /\ closeCalls[l] = 0

\* @type: (Str) => Bool;
L21(l) ==
    closeDue[l] => closeCalls[l] = 0 /\ ~closeOut[l]

\* @type: (Str) => Bool;
L22(l) ==
    (hostPh = "close" /\ hostL = l) => closeCalls[l] = 0 /\ ~closeDue[l]

\* @type: (Str) => Bool;
L23(l) ==
    closeOut[l] => closeCalls[l] = 1

\* @type: (Str) => Bool;
L24(l) ==
    (hostPh = "close" /\ hostL = l) => released[l] /\ m[l] \in Gone

\* @type: (Str) => Bool;
L25(l) ==
    closeOut[l] => released[l] /\ m[l] \in Gone

\* @type: (Str) => Bool;
L26(l) ==
    closeDue[l] => m[l] \in Gone

\* @type: (Str) => Bool;
L27(l) ==
    closeCalls[l] = 1 => released[l] /\ m[l] \in Gone

\* the drained the table owes, holds or has called, and the program waiting for it
\* @type: (Str) => Bool;
L28(l) ==
    refusedFull[l] => waitsDrained[l]

\* @type: (Str) => Bool;
L29(l) ==
    drainDue[l] => waitsDrained[l] /\ ~refusedFull[l]

\* @type: (Str) => Bool;
L30(l) ==
    ((hostPh = "drained" /\ hostL = l) \/ drainOut[l]) =>
           waitsDrained[l] /\ ~drainDue[l] /\ ~refusedFull[l]

\* @type: (Str) => Bool;
L31(l) ==
    closeCalls[l] <= 1

\* @type: (Str) => Bool;
L32(l) ==
    m[l] \in {"Closing", "Withdrawing"} =>
           closeDue[l] \/ (hostPh = "close" /\ hostL = l) \/ closeOut[l]

\* @type: (Str) => Bool;
L33(l) ==
    freed[l] => /\ released[l] /\ m[l] \in Ended /\ ~Busy(l) /\ ~closeDue[l]
                   /\ ~drainDue[l]

\* @type: (Str) => Bool;
L34(l) ==
    released[l] => ~drainDue[l] /\ ~refusedFull[l]

\* incoming
\* @type: (Str) => Bool;
L35(l) ==
    handed[l] = given[l] /\ read[l] <= handed[l]

\* @type: (Str) => Bool;
L36(l) ==
    refusedFull[l] => ~drainDue[l]


\* accepting: a link the program accepted that the session has not taken holds nothing of the
\* session's, on a listener the session holds; the session never opens an accepted link
\* @type: (Str) => Bool;
L37(l) ==
    waiting[l] => /\ l \in Accepts /\ m[l] \notin {"None", "Opening"} /\ ~released[l] /\ ~freed[l]
                  /\ ~Busy(l) /\ ~closeDue[l] /\ ~drainDue[l] /\ wanted[l] = 0 /\ read[l] = 0
                  /\ closeCalls[l] = 0 /\ ~released[AcceptedOn[l]]

\* @type: (Str) => Bool;
L38(l) ==
    l \in Accepts => ~openCalled[l] /\ m[l] # "Opening" /\ ~openOut[l] /\ openAns[l] = "none"

\* @type: (Str) => Bool;
L39(l) ==
    m[l] = "None" => ~waiting[l]

\* the remainder's lent run
\* @type: (Str) => Bool;
L40(l) ==
    lent[l] = (Coop /\ \E w \in Writers : Lends(w, l))

\* @type: (Str) => Bool;
L41(l) ==
    \A w \in Writers : Lends(w, l) => tk[w].s = off[l] /\ off[l] + tk[w].n <= wanted[l]

\* @type: (Str) => Bool;
L42(l) ==
    \A w \in Writers : tk[w].ph = "heard" /\ tk[w].l = l =>
                          /\ offEnd[l] = off[l] + tk[w].n
                          /\ taken[l] = off[l] + (IF tk[w].ans = "took" THEN tk[w].k ELSE 0)

\* @type: (Str) => Bool;
L43(l) ==
    lent[l] => ~freed[l] /\ m[l] # "None"

\* @type: (Str) => Bool;
LinkInv(l) ==
    /\ L1(l)
    /\ L2(l)
    /\ L3(l)
    /\ L4(l)
    /\ L5(l)
    /\ L6(l)
    /\ L7(l)
    /\ L8(l)
    /\ L9(l)
    /\ L10(l)
    /\ L11(l)
    /\ L12(l)
    /\ L13(l)
    /\ L14(l)
    /\ L15(l)
    /\ L16(l)
    /\ L17(l)
    /\ L18(l)
    /\ L19(l)
    /\ L20(l)
    /\ L21(l)
    /\ L22(l)
    /\ L23(l)
    /\ L24(l)
    /\ L25(l)
    /\ L26(l)
    /\ L27(l)
    /\ L28(l)
    /\ L29(l)
    /\ L30(l)
    /\ L31(l)
    /\ L32(l)
    /\ L33(l)
    /\ L34(l)
    /\ L35(l)
    /\ L36(l)
    /\ L37(l)
    /\ L38(l)
    /\ L39(l)
    /\ L40(l)
    /\ L41(l)
    /\ L42(l)
    /\ L43(l)

IndRest ==
    /\ G1
    /\ G2
    /\ G3
    /\ G4
    /\ G5
    /\ G6
    /\ G7
    /\ G8
    /\ G9
    /\ G10
    /\ G11
    /\ G12
    /\ \A l \in Links : LinkInv(l)

IndInv == TypeOK /\ IndRest

(***************************************************************************)
(* What the refinement needs beyond IndInv: facts that hold in every       *)
(* reachable state (AppTransportRefinement.tla proves RefInv inductive     *)
(* given IndInv) and that the promise's guards read.                       *)
(***************************************************************************)
\* A drained the host took is not on a link whose close was called.
\* @type: (Str) => Bool;
R1(l) ==
    (hostPh = "drained" /\ hostL = l) => closeCalls[l] = 0

\* A send that ended the link is still out, or the machine left Open.
\* @type: (Str) => Bool;
R2(l) ==
    fatal[l] /\ m[l] \in {"Open", "Blocked"} => SendHeld(l)

\* The table's mark and the promise's ghost of a writable since the last send began agree.
\* @type: (Str) => Bool;
R3(l) ==
    sinceBegin[l] = writableSince[l]

\* A send out, or answered other than would-block, has seen no would-block since it began.
\* @type: (Str) => Bool;
R4(l) ==
    \A w \in Writers : OnLink(w, l) /\ ~(tk[w].ph = "back" /\ tk[w].ans = "block") =>
                          ~blockedAns[l]

\* An open link with no send whose last send answered would-block saw a writable since.
\* @type: (Str) => Bool;
R5(l) ==
    m[l] = "Open" /\ ~SendHeld(l) /\ blockedAns[l] => writableSince[l]

\* While a send is out on a link that is still Open, the link is ended only by that send's answer.
\* @type: (Str) => Bool;
R6(l) ==
    \A w \in Writers : OnLink(w, l) /\ fatal[l] /\ m[l] \in {"Open", "Blocked"} =>
                          /\ tk[w].ph = "back"
                          /\ \/ tk[w].ans \in {"closed", "failed"}
                             \/ tk[w].ans = "took" /\ l \in Datagram /\ tk[w].k < tk[w].n

RefInv == \A l \in Links : R1(l) /\ R2(l) /\ R3(l) /\ R4(l) /\ R5(l) /\ R6(l)

\* IndInv and RefInv with every count bounded, for Apalache, whose solver needs a finite set where
\* TypeOK says Nat; TypeOKBounded implies TypeOK. The judge checks it inductive at the constants of
\* each AppTransport_inductive*.cfg (models.json, "inductive").
TypeOKBounded ==
    /\ m \in [Links -> Machine]
    /\ released \in [Links -> BOOLEAN] /\ freed \in [Links -> BOOLEAN]
    /\ closeDue \in [Links -> BOOLEAN] /\ drainDue \in [Links -> BOOLEAN]
    /\ sending \in [Links -> BOOLEAN] /\ writables \in [Links -> 0..(WrapAt - 1)]
    /\ sinceBegin \in [Links -> BOOLEAN]
    /\ calls \in [Links -> 0..2]
    /\ openOut \in [Links -> BOOLEAN] /\ closeOut \in [Links -> BOOLEAN]
    /\ drainOut \in [Links -> BOOLEAN] /\ tcalls \in [Links -> 0..2]
    /\ openCalled \in [Links -> BOOLEAN] /\ closeCalls \in [Links -> 0..2]
    /\ openAns \in [Links -> {"none", "up", "pending", "refused"}]
    /\ hostPh \in {"idle", "close", "drained"} /\ hostL \in Links \cup {NoLink}
    /\ wanted \in [Links -> 0..MaxOut] /\ off \in [Links -> 0..MaxOut]
    /\ offEnd \in [Links -> 0..MaxOut]
    /\ tk \in [Writers -> Ticket]
    /\ taken \in [Links -> 0..MaxOut] /\ blocks \in [Links -> 0..MaxBlocks]
    /\ owesWritable \in [Links -> BOOLEAN] /\ spurious \in [Links -> 0..MaxSpurious]
    /\ pendingOpen \in [Links -> BOOLEAN]
    /\ blockedAns \in [Links -> BOOLEAN] /\ writableSince \in [Links -> BOOLEAN]
    /\ fatal \in [Links -> BOOLEAN]
    /\ handed \in [Links -> 0..MaxIn] /\ read \in [Links -> 0..MaxIn]
    /\ refusedFull \in [Links -> BOOLEAN] /\ waitsDrained \in [Links -> BOOLEAN]
    /\ given \in [Links -> 0..MaxIn]
    /\ waiting \in [Links -> BOOLEAN] /\ lent \in [Links -> BOOLEAN]

IndInvBounded == TypeOKBounded /\ IndRest /\ RefInv

(***************************************************************************)
(* The promise                                                             *)
(***************************************************************************)
\* The call of the session's out on a link, and where the link stands, as the promise names them.
\* Each is a chain of IF: the first condition that holds names the value.
CallOf(l) ==
    IF closeOut[l] THEN "close"
    ELSE IF drainOut[l] THEN "drained"
    ELSE IF openOut[l] THEN "open"
    ELSE IF \E w \in Writers : tk[w].ph = "out" /\ tk[w].l = l THEN "send"
    ELSE "none"

StOf(l) ==
    IF m[l] = "None" THEN "none"
    ELSE IF freed[l] THEN "released"
    ELSE IF m[l] = "Opening" THEN "opening"
    ELSE IF m[l] \in {"Open", "Blocked"} THEN "up"
    ELSE IF m[l] \in {"Closing", "Withdrawing"} THEN "closing"
    ELSE IF closeDue[l] \/ closeOut[l] \/ (hostPh = "close" /\ hostL = l) THEN "closing"
    ELSE IF closeCalls[l] > 0 THEN "released"
    ELSE IF released[l] /\ (CallOf(l) # "none" \/ (hostPh # "idle" /\ hostL = l))
         THEN "leaving"
    ELSE IF released[l] THEN "released"
    ELSE "gone"

\* A drained the table owes, or one the host took and has not called.
DrainOwedOf(l) == drainDue[l] \/ (hostPh = "drained" /\ hostL = l)

AbsSt == [l \in Links |-> StOf(l)]
AbsCall == [l \in Links |-> CallOf(l)]
AbsCloseCalled == [l \in Links |-> closeCalls[l] > 0]
AbsDrainOwed == [l \in Links |-> DrainOwedOf(l)]

S == INSTANCE AppTransportService WITH
        st <- AbsSt, call <- AbsCall,
        openCalled <- openCalled, closeCalled <- AbsCloseCalled,
        wanted <- wanted, taken <- taken, offEnd <- offEnd,
        blockedAns <- blockedAns, writableSince <- writableSince, failedAns <- fatal,
        handed <- handed, read <- read, given <- given,
        refusedFull <- refusedFull, drainOwed <- AbsDrainOwed, pending <- waiting

Refines == S!Spec

(***************************************************************************)
(* Mutants. Each is a step that a configuration which must fail puts in    *)
(* place of one of this module's (TLC's "<-"), declared there "against"    *)
(* it; no step here reads one.                                             *)
(***************************************************************************)
\* For HostTakeClose: next_due hands a close out and leaves it due, so it is handed out again.
HostTakeCloseKeepsDue(l) ==
    /\ hostPh = "idle" /\ closeDue[l] /\ MayCall(l)
    /\ hostPh' = "close" /\ hostL' = l
    /\ tcalls' = [tcalls EXCEPT ![l] = @ + 1]
    /\ freed' = [freed EXCEPT ![l] = @ \/ Done(l, m[l], released[l], closeDue[l], drainDue[l],
                                                 "close", l, tcalls[l] + 1)]
    /\ UNCHANGED <<m, released, closeDue, drainDue, sending, writables, sinceBegin>>
    /\ UNCHANGED <<calls, openOut, closeOut, drainOut, openCalled, closeCalls, openAns>>
    /\ UNCHANGED <<wanted, off, offEnd, tk, taken, blocks, owesWritable, spurious, pendingOpen,
                      blockedAns, writableSince, fatal, handed, read, refusedFull, waitsDrained,
                      given>>
    /\ UNCHANGED <<waiting, lent>>

\* For ProgramClosed: an end that forgets whether the link came up, every link the program says is
\* gone read as one that never came up, as a table with one closed state answers it.
ProgramClosedForgetsUp(l) ==
    /\ Held(l) /\ m[l] \notin Ended /\ Named(l)
    /\ m' = [m EXCEPT ![l] = "Refused"]
    /\ pendingOpen' = [pendingOpen EXCEPT ![l] = FALSE]
    /\ freed' = [freed EXCEPT ![l] = Done(l, "Refused", released[l], closeDue[l], drainDue[l],
                                         hostPh, hostL, tcalls[l])]
    /\ UNCHANGED <<released, closeDue, drainDue, sending, writables, sinceBegin>>
    /\ UNCHANGED <<taken, blocks, owesWritable, spurious>>
    /\ UNCHANGED <<calls, openOut, closeOut, drainOut, tcalls, openCalled, closeCalls, openAns,
                      hostPh, hostL, wanted, off, offEnd, tk, blockedAns, writableSince, fatal,
                      handed, read, refusedFull, waitsDrained, given>>
    /\ UNCHANGED <<waiting, lent>>

\* For ProgramClosed: an end told on a link the session is letting go takes back the close the link
\* owes, as a table that reads every end the program tells as one told first.
ProgramClosedTakesBackClose(l) ==
    /\ Held(l) /\ m[l] \notin Ended /\ Named(l)
    /\ m' = [m EXCEPT ![l] = EndOf(l)]
    /\ pendingOpen' = [pendingOpen EXCEPT ![l] = FALSE]
    /\ closeDue' = [closeDue EXCEPT ![l] = FALSE]
    /\ freed' = [freed EXCEPT ![l] = Done(l, EndOf(l), released[l], FALSE, drainDue[l],
                                         hostPh, hostL, tcalls[l])]
    /\ UNCHANGED <<released, drainDue, sending, writables, sinceBegin>>
    /\ UNCHANGED <<taken, blocks, owesWritable, spurious>>
    /\ UNCHANGED <<calls, openOut, closeOut, drainOut, tcalls, openCalled, closeCalls, openAns,
                      hostPh, hostL, wanted, off, offEnd, tk, blockedAns, writableSince, fatal,
                      handed, read, refusedFull, waitsDrained, given>>
    /\ UNCHANGED <<waiting, lent>>

\* For Writable: the counter of writables wraps one past its modulus.
WritableOverWrap(l) ==
    /\ Held(l) /\ m[l] \notin Ended
    /\ owesWritable[l] \/ spurious[l] < MaxSpurious
    /\ owesWritable' = [owesWritable EXCEPT ![l] = FALSE]
    /\ spurious' = IF owesWritable[l] THEN spurious ELSE [spurious EXCEPT ![l] = @ + 1]
    /\ writables' = [writables EXCEPT ![l] = (@ + 1) % (WrapAt + 1)]
    /\ sinceBegin' = [sinceBegin EXCEPT ![l] = TRUE]
    /\ writableSince' = [writableSince EXCEPT ![l] = TRUE]
    /\ m' = IF m[l] = "Blocked" THEN [m EXCEPT ![l] = "Open"] ELSE m
    /\ UNCHANGED <<released, freed, closeDue, drainDue, sending>>
    /\ UNCHANGED <<taken, blocks, pendingOpen, blockedAns, fatal>>
    /\ UNCHANGED <<calls, openOut, closeOut, drainOut, tcalls, openCalled, closeCalls, openAns,
                      hostPh, hostL, wanted, off, offEnd, tk, handed, read, refusedFull,
                      waitsDrained, given>>
    /\ UNCHANGED <<waiting, lent>>

====
