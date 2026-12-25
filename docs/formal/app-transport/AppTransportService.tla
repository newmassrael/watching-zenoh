---- MODULE AppTransportService ----
(***************************************************************************)
(* What a program that supplies a session's transport, and the session     *)
(* that runs over it, may rely on, with no mechanism (SCE ADR 0115, D1):   *)
(* the contract of zext_transport_t in                                     *)
(* crates/wz-capi-port/include/zext/transport.h, "the program's transport" *)
(* and the sections this names.                                            *)
(*                                                                         *)
(* A link is named by the session before the program is asked to open it  *)
(* (HANDLES). The session makes one call at a time on a link (open, send,  *)
(* close, drained; THREADS); the program's own calls and events may come   *)
(* at any time, from any thread, also while a call of the session is out.  *)
(*                                                                         *)
(* Bytes are counted, not carried: the session's outgoing bytes on a link  *)
(* are numbered 1, 2, ... in the order it wrote them (wanted counts them), *)
(* and the program's incoming bytes likewise (given counts them).          *)
(*                                                                         *)
(* Outgoing: a send offers the next bytes the program has not taken,       *)
(* taken+1 to offEnd, and the program takes a prefix of them (a partial    *)
(* send); the session never offers a byte twice nor skips one ("sends the  *)
(* rest from n"). After a send answered would-block the session makes no   *)
(* send on the link until the program reports writable, unless a writable  *)
(* came after that send began ("is not lost: that send is made again").    *)
(* A send answered closed or failed, or on a datagram link taken only in   *)
(* part, ends the link's sends.                                            *)
(*                                                                         *)
(* Incoming: the program hands in a run of its next bytes; the session     *)
(* takes the whole run or nothing (THE RECEIVE BOUND), and reads what it   *)
(* took in order, also after the program said the link is gone. A run     *)
(* longer than the bound is refused; a run past the room of a queue that   *)
(* is not empty is refused as full, and once the session has read the      *)
(* queue down to half it tells the program drained.                        *)
(*                                                                         *)
(* The end of a link: the program may say the link is gone; the session    *)
(* then never closes it on the program, and a gone link the session lets   *)
(* go is leaving until any call of the session's still out on it returns.  *)
(* When the session lets go of a link that is not gone, it calls the       *)
(* program's close once; until that close returns the link is closing.    *)
(* The two ends may cross: the program may say a closing link is gone,     *)
(* before its close is called or while it is out. That changes nothing     *)
(* here: the link stays closing, and its close is still called once. A     *)
(* link is gone from when the session hears its end, so a link let go      *)
(* after the program answered a send closed and before the session heard   *)
(* the answer is closing too, and a program that ends a link itself may    *)
(* still meet its close.                                                   *)
(* While a link is held (closing, gone, leaving) the program's calls on it *)
(* are refused as closed; once released, as unknown. No call of the        *)
(* session's is out on a released link.                                    *)
(*                                                                         *)
(* Accepting: on a listener that is up the program may accept a link,     *)
(* which is up from the start and never opened by the session; a listener  *)
(* carries no bytes. Letting a listener go lets go, at once, every link    *)
(* accepted on it that the session never took.                             *)
(*                                                                         *)
(* Taken as given: the program takes no byte it was not offered.           *)
(***************************************************************************)
EXTENDS Naturals

CONSTANTS
    \* the links of the transport
    \* @type: Set(Str);
    Links,
    \* the links whose kind is a datagram link
    \* @type: Set(Str);
    Datagram,
    \* the most bytes the session writes on a link
    \* @type: Int;
    MaxOut,
    \* the most bytes the program hands in on a link
    \* @type: Int;
    MaxIn,
    \* the receive bound of a link, in bytes (APP_LINK_QUEUE_BYTES), at least 1
    \* @type: Int;
    Queue,
    \* the listeners, which carry nothing themselves; the links the program may accept, and the
    \* listener each is accepted on
    \* @type: Set(Str);
    Listeners,
    \* @type: Set(Str);
    Accepts,
    \* @type: Str -> Str;
    AcceptedOn

ASSUME /\ Datagram \subseteq Links /\ MaxOut \in Nat /\ MaxIn \in Nat /\ Queue \in Nat \ {0}
       /\ Listeners \subseteq Links /\ Accepts \subseteq Links /\ Listeners \cap Accepts = {}
       /\ Listeners \cap Datagram = {} /\ AcceptedOn \in [Accepts -> Listeners]

States == {"none", "opening", "up", "gone", "closing", "leaving", "released"}
Calls == {"none", "open", "send", "close", "drained"}

VARIABLES
    \* Per link: where it stands, as the program's calls on it are answered; the call of the
    \* session's out on it; whether the session's open and close were called; bytes the session
    \* wrote and the program took; the last byte the last send offered; the last send answered
    \* would-block, and a writable came since the last send began; a send answered closed or failed,
    \* or a datagram taken in part; bytes the program handed in that the session took and read; the
    \* program's next run starts at given + 1; a run refused as full and not yet read down to half,
    \* and a drained owed.
    \* @type: Str -> Str;
    st,
    \* @type: Str -> Str;
    call,
    \* @type: Str -> Bool;
    openCalled,
    \* @type: Str -> Bool;
    closeCalled,
    \* @type: Str -> Int;
    wanted,
    \* @type: Str -> Int;
    taken,
    \* @type: Str -> Int;
    offEnd,
    \* @type: Str -> Bool;
    blockedAns,
    \* @type: Str -> Bool;
    writableSince,
    \* @type: Str -> Bool;
    failedAns,
    \* @type: Str -> Int;
    handed,
    \* @type: Str -> Int;
    read,
    \* @type: Str -> Int;
    given,
    \* @type: Str -> Bool;
    refusedFull,
    \* @type: Str -> Bool;
    drainOwed,
    \* a link the program accepted that the session has not taken
    \* @type: Str -> Bool;
    pending

vars == <<st, call, openCalled, closeCalled, wanted, taken, offEnd, blockedAns, writableSince,
          failedAns, handed, read, given, refusedFull, drainOwed, pending>>

Held(l) == st[l] \notin {"none", "released"}

TypeOK ==
    /\ st \in [Links -> States]
    /\ call \in [Links -> Calls]
    /\ openCalled \in [Links -> BOOLEAN] /\ closeCalled \in [Links -> BOOLEAN]
    /\ wanted \in [Links -> 0..MaxOut] /\ taken \in [Links -> 0..MaxOut]
    /\ offEnd \in [Links -> 0..MaxOut]
    /\ blockedAns \in [Links -> BOOLEAN] /\ writableSince \in [Links -> BOOLEAN]
    /\ failedAns \in [Links -> BOOLEAN]
    /\ handed \in [Links -> 0..MaxIn] /\ read \in [Links -> 0..MaxIn]
    /\ given \in [Links -> 0..MaxIn]
    /\ refusedFull \in [Links -> BOOLEAN] /\ drainOwed \in [Links -> BOOLEAN]
    /\ pending \in [Links -> BOOLEAN]

Init ==
    /\ st = [l \in Links |-> "none"]
    /\ call = [l \in Links |-> "none"]
    /\ openCalled = [l \in Links |-> FALSE] /\ closeCalled = [l \in Links |-> FALSE]
    /\ wanted = [l \in Links |-> 0] /\ taken = [l \in Links |-> 0]
    /\ offEnd = [l \in Links |-> 0]
    /\ blockedAns = [l \in Links |-> FALSE] /\ writableSince = [l \in Links |-> FALSE]
    /\ failedAns = [l \in Links |-> FALSE]
    /\ handed = [l \in Links |-> 0] /\ read = [l \in Links |-> 0]
    /\ given = [l \in Links |-> 0]
    /\ refusedFull = [l \in Links |-> FALSE] /\ drainOwed = [l \in Links |-> FALSE]
    /\ pending = [l \in Links |-> FALSE]

\* The end of a call of the session's may release a link that was leaving.
Ended(l) == {st, IF st[l] = "leaving" THEN [st EXCEPT ![l] = "released"] ELSE st}

\* The session names a link before it asks the program to open it.
Reserve(l) ==
    /\ st[l] = "none" /\ l \notin Accepts
    /\ st' = [st EXCEPT ![l] = "opening"]
    /\ UNCHANGED <<call, openCalled, closeCalled, wanted, taken, offEnd, blockedAns, writableSince,
                   failedAns, handed, read, given, refusedFull, drainOwed>>
    /\ UNCHANGED pending

\* The session writes a byte on a link it holds.
Write(l) ==
    /\ Held(l) /\ ~pending[l] /\ l \notin Listeners /\ wanted[l] < MaxOut
    /\ wanted' = [wanted EXCEPT ![l] = @ + 1]
    /\ UNCHANGED <<st, call, openCalled, closeCalled, taken, offEnd, blockedAns, writableSince,
                   failedAns, handed, read, given, refusedFull, drainOwed>>
    /\ UNCHANGED pending

OpenBegin(l) ==
    /\ st[l] = "opening" /\ call[l] = "none" /\ ~openCalled[l]
    /\ call' = [call EXCEPT ![l] = "open"]
    /\ openCalled' = [openCalled EXCEPT ![l] = TRUE]
    /\ UNCHANGED <<st, closeCalled, wanted, taken, offEnd, blockedAns, writableSince, failedAns,
                   handed, read, given, refusedFull, drainOwed>>
    /\ UNCHANGED pending

\* The program's open returns. What it answered takes effect as Up or Gone when the session hears
\* it; a report the program made from its own thread before its open returned stands.
OpenEnd(l) ==
    /\ call[l] = "open"
    /\ call' = [call EXCEPT ![l] = "none"]
    /\ st' \in Ended(l)
    /\ UNCHANGED <<openCalled, closeCalled, wanted, taken, offEnd, blockedAns, writableSince,
                   failedAns, handed, read, given, refusedFull, drainOwed>>
    /\ UNCHANGED pending

\* The link comes up: the program reported it connected, or the session heard its open up.
Up(l) ==
    /\ st[l] = "opening"
    /\ st' = [st EXCEPT ![l] = "up"]
    /\ UNCHANGED <<call, openCalled, closeCalled, wanted, taken, offEnd, blockedAns, writableSince,
                   failedAns, handed, read, given, refusedFull, drainOwed>>
    /\ UNCHANGED pending

\* The link goes: the program said it is gone or refused its open, or the session heard a send
\* that ended it. Only a link not let go goes: the same said of a closing link is no step here, and
\* leaves CloseBegin and CloseEnd its one way to released.
Gone(l) ==
    /\ st[l] \in {"opening", "up"}
    /\ st' = [st EXCEPT ![l] = "gone"]
    /\ UNCHANGED <<call, openCalled, closeCalled, wanted, taken, offEnd, blockedAns, writableSince,
                   failedAns, handed, read, given, refusedFull, drainOwed>>
    /\ UNCHANGED pending

SendBegin(l) ==
    /\ st[l] = "up" /\ call[l] = "none" /\ ~failedAns[l] /\ l \notin Listeners
    /\ ~(blockedAns[l] /\ ~writableSince[l])
    /\ \E n \in 1..(wanted[l] - taken[l]) : offEnd' = [offEnd EXCEPT ![l] = taken[l] + n]
    /\ call' = [call EXCEPT ![l] = "send"]
    /\ writableSince' = [writableSince EXCEPT ![l] = FALSE]
    /\ blockedAns' = [blockedAns EXCEPT ![l] = FALSE]
    /\ UNCHANGED <<st, openCalled, closeCalled, wanted, taken, failedAns, handed, read, given,
                   refusedFull, drainOwed>>
    /\ UNCHANGED pending

\* The program's send returns: it took k of the offered bytes, from the first, or answered
\* would-block, closed or failed.
SendEnd(l) ==
    /\ call[l] = "send"
    /\ call' = [call EXCEPT ![l] = "none"]
    /\ \/ \E k \in 1..(offEnd[l] - taken[l]) :
             /\ taken' = [taken EXCEPT ![l] = @ + k]
             /\ failedAns' = IF l \in Datagram /\ k < offEnd[l] - taken[l]
                             THEN [failedAns EXCEPT ![l] = TRUE] ELSE failedAns
             /\ UNCHANGED blockedAns
       \/ /\ blockedAns' = [blockedAns EXCEPT ![l] = TRUE]
          /\ UNCHANGED <<taken, failedAns>>
       \/ /\ failedAns' = [failedAns EXCEPT ![l] = TRUE]
          /\ UNCHANGED <<taken, blockedAns>>
    /\ st' \in Ended(l)
    /\ UNCHANGED <<openCalled, closeCalled, wanted, offEnd, writableSince, handed, read, given,
                   refusedFull, drainOwed>>
    /\ UNCHANGED pending

\* The program reports the link writable.
Writable(l) ==
    /\ Held(l)
    /\ writableSince' = [writableSince EXCEPT ![l] = TRUE]
    /\ UNCHANGED <<st, call, openCalled, closeCalled, wanted, taken, offEnd, blockedAns, failedAns,
                   handed, read, given, refusedFull, drainOwed>>
    /\ UNCHANGED pending

\* The program hands in its next k bytes. The session takes all of them or none.
Hand(l) ==
    /\ Held(l) /\ l \notin Listeners
    /\ \E k \in 1..(MaxIn - given[l]) :
          IF st[l] = "up" /\ k <= Queue
          THEN IF handed[l] # read[l] /\ handed[l] - read[l] + k > Queue
               THEN /\ refusedFull' = [refusedFull EXCEPT ![l] = TRUE]
                    /\ UNCHANGED <<handed, given>>
               ELSE /\ handed' = [handed EXCEPT ![l] = @ + k]
                    /\ given' = [given EXCEPT ![l] = @ + k]
                    /\ UNCHANGED refusedFull
          ELSE UNCHANGED <<handed, given, refusedFull>>
    /\ UNCHANGED <<st, call, openCalled, closeCalled, wanted, taken, offEnd, blockedAns,
                   writableSince, failedAns, read, drainOwed>>
    /\ UNCHANGED pending

\* The session reads the next byte it took. Read down to half of its bound after a refusal for
\* full, the link owes the program drained.
Read(l) ==
    /\ Held(l) /\ ~pending[l] /\ read[l] < handed[l]
    /\ read' = [read EXCEPT ![l] = @ + 1]
    /\ IF refusedFull[l] /\ 2 * (handed[l] - (read[l] + 1)) <= Queue
       THEN /\ refusedFull' = [refusedFull EXCEPT ![l] = FALSE]
            /\ drainOwed' = [drainOwed EXCEPT ![l] = TRUE]
       ELSE UNCHANGED <<refusedFull, drainOwed>>
    /\ UNCHANGED <<st, call, openCalled, closeCalled, wanted, taken, offEnd, blockedAns,
                   writableSince, failedAns, handed, given>>
    /\ UNCHANGED pending

\* The program is told drained only before the session calls its close.
DrainedBegin(l) ==
    /\ Held(l) /\ ~closeCalled[l] /\ call[l] = "none" /\ drainOwed[l]
    /\ call' = [call EXCEPT ![l] = "drained"]
    /\ drainOwed' = [drainOwed EXCEPT ![l] = FALSE]
    /\ UNCHANGED <<st, openCalled, closeCalled, wanted, taken, offEnd, blockedAns, writableSince,
                   failedAns, handed, read, given, refusedFull>>
    /\ UNCHANGED pending

DrainedEnd(l) ==
    /\ call[l] = "drained"
    /\ call' = [call EXCEPT ![l] = "none"]
    /\ st' \in Ended(l)
    /\ UNCHANGED <<openCalled, closeCalled, wanted, taken, offEnd, blockedAns, writableSince,
                   failedAns, handed, read, given, refusedFull, drainOwed>>
    /\ UNCHANGED pending

\* The session lets the link go: a link that is not gone is to be closed on the program, a gone
\* link leaves. A link let go may forget the drained it owed. Letting a listener go lets go, in the
\* same step, every link accepted on it that the session never took.
LetGo(j) ==
    IF st[j] # "gone" THEN {"closing"}
    ELSE IF call[j] = "none" THEN {"leaving", "released"} ELSE {"leaving"}

Release(l) ==
    /\ st[l] \in {"opening", "up", "gone"} /\ ~pending[l]
    /\ LET Rel == {l} \cup {a \in Accepts : pending[a] /\ AcceptedOn[a] = l}
       IN /\ \A j \in Rel : st[j] \in {"opening", "up", "gone"}
          /\ \E g \in [Rel -> States] :
                /\ \A j \in Rel : g[j] \in LetGo(j)
                /\ st' = [j \in Links |-> IF j \in Rel THEN g[j] ELSE st[j]]
          /\ \E rf \in SUBSET Rel :
                refusedFull' = [j \in Links |-> IF j \in rf THEN FALSE ELSE refusedFull[j]]
          /\ \E dz \in SUBSET Rel :
                drainOwed' = [j \in Links |-> IF j \in dz THEN FALSE ELSE drainOwed[j]]
          /\ pending' = [j \in Links |-> IF j \in Rel THEN FALSE ELSE pending[j]]
    /\ UNCHANGED <<call, openCalled, closeCalled, wanted, taken, offEnd, blockedAns, writableSince,
                   failedAns, handed, read, given>>

\* The program accepts a link on a listener that is up: the link is up from the start, and the
\* session never asks the program to open it.
Accept(l) ==
    /\ l \in Accepts /\ st[l] = "none" /\ st[AcceptedOn[l]] = "up"
    /\ st' = [st EXCEPT ![l] = "up"]
    /\ pending' = [pending EXCEPT ![l] = TRUE]
    /\ UNCHANGED <<call, openCalled, closeCalled, wanted, taken, offEnd, blockedAns, writableSince,
                   failedAns, handed, read, given, refusedFull, drainOwed>>

\* The session takes a link accepted on a listener.
Take(l) ==
    /\ pending[l]
    /\ pending' = [pending EXCEPT ![l] = FALSE]
    /\ UNCHANGED <<st, call, openCalled, closeCalled, wanted, taken, offEnd, blockedAns,
                   writableSince, failedAns, handed, read, given, refusedFull, drainOwed>>

CloseBegin(l) ==
    /\ st[l] = "closing" /\ call[l] = "none" /\ ~closeCalled[l]
    /\ call' = [call EXCEPT ![l] = "close"]
    /\ closeCalled' = [closeCalled EXCEPT ![l] = TRUE]
    /\ UNCHANGED <<st, openCalled, wanted, taken, offEnd, blockedAns, writableSince, failedAns,
                   handed, read, given, refusedFull, drainOwed>>
    /\ UNCHANGED pending

\* A link the session let go owes the program no drained.
ForgetDrained(l) ==
    /\ st[l] \in {"closing", "leaving", "released"} /\ drainOwed[l]
    /\ drainOwed' = [drainOwed EXCEPT ![l] = FALSE]
    /\ UNCHANGED <<st, call, openCalled, closeCalled, wanted, taken, offEnd, blockedAns,
                   writableSince, failedAns, handed, read, given, refusedFull>>
    /\ UNCHANGED pending

\* A leaving link the session owes no call is released.
Leave(l) ==
    /\ st[l] = "leaving" /\ call[l] = "none"
    /\ st' = [st EXCEPT ![l] = "released"]
    /\ drainOwed' \in {drainOwed, [drainOwed EXCEPT ![l] = FALSE]}
    /\ UNCHANGED <<call, openCalled, closeCalled, wanted, taken, offEnd, blockedAns, writableSince,
                   failedAns, handed, read, given, refusedFull>>
    /\ UNCHANGED pending

CloseEnd(l) ==
    /\ call[l] = "close"
    /\ call' = [call EXCEPT ![l] = "none"]
    /\ st' = [st EXCEPT ![l] = "released"]
    /\ UNCHANGED <<openCalled, closeCalled, wanted, taken, offEnd, blockedAns, writableSince,
                   failedAns, handed, read, given, refusedFull, drainOwed>>
    /\ UNCHANGED pending

Next ==
    \E l \in Links :
        \/ Reserve(l) \/ Write(l) \/ OpenBegin(l) \/ OpenEnd(l) \/ Up(l) \/ Gone(l)
        \/ SendBegin(l) \/ SendEnd(l) \/ Writable(l) \/ Hand(l) \/ Read(l)
        \/ DrainedBegin(l) \/ DrainedEnd(l) \/ ForgetDrained(l) \/ Release(l) \/ Leave(l)
        \/ CloseBegin(l) \/ CloseEnd(l) \/ Accept(l) \/ Take(l)

Spec == Init /\ [][Next]_vars

(***************************************************************************)
(* Sentences every behaviour of Spec keeps.                                *)
(***************************************************************************)
\* The program took only bytes it was offered, in order.
TakenInOrder ==
    \A l \in Links : taken[l] <= wanted[l] /\ (call[l] = "send" => taken[l] < offEnd[l])
\* The session read only bytes the program handed in and it took.
ReadInOrder == \A l \in Links : read[l] <= handed[l] /\ handed[l] = given[l]
\* No call of the session's is out on a released link.
NothingAfterRelease == \A l \in Links : st[l] = "released" => call[l] = "none"
\* The session never asks the program to open a link the program accepted, and sends on and reads
\* from no listener.
AcceptedNeverOpened == \A l \in Accepts : ~openCalled[l]
ListenersCarryNothing == \A l \in Listeners : wanted[l] = 0 /\ handed[l] = 0
\* The program's close is called only on a link the session let go before it heard the link end: the
\* program may have said it is gone since, and its close still comes, once.
CloseOnlyWhenLetGo == \A l \in Links : call[l] = "close" => st[l] = "closing"
====
