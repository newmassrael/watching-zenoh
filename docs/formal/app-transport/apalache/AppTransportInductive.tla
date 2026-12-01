---- MODULE AppTransportInductive ----
(***************************************************************************)
(* The obligations of IndInv for Apalache: the constants of a holding      *)
(* configuration, the types bounded so that the solver reads them, and the *)
(* safety the invariant implies.                                           *)
(*   base     Init => IndInvA                       (--init=Init)          *)
(*   step     IndInvA /\ Next => IndInvA'            (--init=IndInvA)       *)
(*   implies  IndInvA => Safety                      (--inv=Safety)         *)
(***************************************************************************)
EXTENDS AppTransport

\* Two links, one of them a datagram link, at the same bounds.
ConstInitWide ==
    /\ Links = {"l1", "d1"} /\ Datagram = {"d1"} /\ MaxOut = 3 /\ MaxIn = 3 /\ Queue = 2
    /\ Writers = {"w1", "w2"} /\ MaxBlocks = 2 /\ MaxSpurious = 1
    /\ WritableMark = "flag" /\ WrapAt = 4 /\ NoLink = "nolink"
    /\ SeeWritables = TRUE /\ ResumeAtOffset = TRUE /\ OneCallPerLink = TRUE
    /\ RefuseTakesNothing = TRUE /\ DrainedAtHalf = TRUE /\ NoCloseOnGone = TRUE
    /\ FreeWhenNoCallOut = TRUE /\ ReleaseOwesNoDrained = TRUE

ConstInit ==
    /\ Links = {"l1"} /\ Datagram = {} /\ MaxOut = 3 /\ MaxIn = 3 /\ Queue = 2
    /\ Writers = {"w1", "w2"} /\ MaxBlocks = 2 /\ MaxSpurious = 1
    /\ WritableMark = "flag" /\ WrapAt = 4 /\ NoLink = "nolink"
    /\ SeeWritables = TRUE /\ ResumeAtOffset = TRUE /\ OneCallPerLink = TRUE
    /\ RefuseTakesNothing = TRUE /\ DrainedAtHalf = TRUE /\ NoCloseOnGone = TRUE
    /\ FreeWhenNoCallOut = TRUE /\ ReleaseOwesNoDrained = TRUE

\* TypeOK with every count bounded, which the solver needs in place of Nat.
TypeOKA ==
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

IndInvA == TypeOKA /\ IndRest

Safety == OffsetIsTaken /\ HandedIsGiven /\ OneCall /\ BlockedOwed /\ CloseOnce /\ NothingOnFreed
====
